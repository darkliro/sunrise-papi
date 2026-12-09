# PlaceholderAPI Parity Audit for `sunrise-papi`

Research pass for the first-party, pure-Rust PlaceholderAPI engine that Sunrise bundles.
Read-only audit: every claim below is either traced to a `file:line` in an oracle checkout or
marked **[assumption]**.

## 1. Scope and oracle pins

| Oracle | Checkout | Commit | Date |
| --- | --- | --- | --- |
| Core plugin + API | `/tmp/upstream-papi` | `27ec162393ae4bf64f8acf9d991d2a0c14b1601a` | 2026-10-24 |
| `Player` expansion | `/tmp/upstream-player-expansion` | `f7fb268` | 2026-06-07 |
| `Server` expansion | `/tmp/upstream-server-expansion` | `d3093d3` | 2025-12-25 |
| `Vault` expansion | `/tmp/upstream-vault-expansion` | `111d2d0` | 2024-02-15 |
| `Essentials` expansion | `/tmp/upstream-essentials-expansion` | `08f73fc` | 2026-04-10 |
| NEZNAMY/TAB (bridge user) | `/tmp/upstream-tab` | `0ea29f6` | 2026-12-07 |
| EssentialsX (bridge target) | `/tmp/upstream-essentialsx` | `f25c56a` | 2026-12-08 |

Core project version: **2.12.4-DEV** (`build.gradle.kts:12`). 65 Java sources under
`src/main/java`; the load-bearing ones are `PlaceholderAPI.java`, `replacer/CharsReplacer.java`,
`expansion/PlaceholderExpansion.java`, `expansion/manager/LocalExpansionManager.java`,
`configuration/PlaceholderAPIConfig.java`, and `commands/**`.

Audit method: source reading only (no build, no server boot). Counts below come from `grep`
over these checkouts and were spot-checked by hand.

---

## 2. Upstream architecture

PlaceholderAPI is deliberately thin:

1. **Static API facade** — `PlaceholderAPI` holds two `CharsReplacer` instances
   (`Closure.PERCENT`, `Closure.BRACKET`) and three regex patterns
   (`PlaceholderAPI.java:43-49`). All `setPlaceholders*` methods delegate to the replacer with a
   lookup function bound to the `LocalExpansionManager` (`PlaceholderAPI.java:73-79`).
2. **Expansion model** — one abstract class (`PlaceholderExpansion`) plus capability interfaces
   (`Relational`, `Taskable`, `Cacheable`, `Cleanable`, `Configurable`, `VersionSpecific`).
3. **Registry** — `LocalExpansionManager`: a `ConcurrentHashMap<String, PlaceholderExpansion>`
   guarded by a `ReentrantLock`, jar discovery, lifecycle fan-out, Bukkit events.
4. **Cloud catalogue** — `CloudExpansionManager`: HTTP fetch from
   `https://ecloud.placeholderapi.com/api/v3/?platform=bukkit`, local JSON cache, jar download.
5. **Commands** — `/papi <help|info|list|dump|parse|bcparse|cmdparse|parserel|reload|version|register|unregister|ecloud …>`.
6. **Expansions ship separately.** The core config says it outright: *"No placeholders are
   provided with this plugin by default."* (`src/main/resources/config.yml:11`). The ubiquitous
   first-party ones are the `player`, `server`, `vault`, `essentials` and `tab` expansions.

Sunrise port boundary: the **engine + registry + expansion contract + the five expansions**.
No jar loading, no Bukkit, no eCloud HTTP in the default build.

---

## 3. Parser semantics (authoritative)

All placeholder parsing is `CharsReplacer.apply` (`replacer/CharsReplacer.java:52-146`). There is
no regex on this path; `PLACEHOLDER_PATTERN` is exported for API consumers but not used by the
replacer. Faithful Rust behaviour is a **single left-to-right pass**:

```
resolve(text, closure, lookup):
    head = closure.head          # '%' or '{'
    tail = closure.tail          # '%' or '}'
    start = text.index(head)
    if none: return text
    out = ""
    cursor = text[0..start]
    loop:
        end = text.index(tail, start+1)
        if none: out += text[start..]; return out          # unmatched opener stays literal
        underscore = -1
        for i in start+1 .. end:
            if text[i] == ' ' and underscore == -1:
                # space before the first '_' invalidates the whole candidate
                out += head
                cursor = start+1
                start = text.index(head, cursor)
                if none: goto finish
                continue loop
            if text[i] == '_' and underscore == -1:
                underscore = i
        if underscore == -1:
            out += text[start..=end]                        # no separator: literal passthrough
        else:
            identifier = text[start+1 .. underscore]
            params     = text[underscore+1 .. end]          # "" when underscore == end-1
            expansion  = lookup(identifier.lowercase(ROOT))
            value      = expansion?.on_request(player, params)   # Option<String>
            if value is Some(v): out += v
            else:                out += head + identifier + '_' + params + tail
        cursor = end+1
        start = text.index(head, cursor)
        if none: break
    out += text[cursor..]
    return out
```

Observable consequences that tests must lock down:

| Behaviour | Upstream anchor | Consequence |
| --- | --- | --- |
| Space before the first `_` invalidates the candidate | `CharsReplacer.java:90-102` | `%a b_c%` stays literal, and only the leading `%` is consumed before the scan resumes at `cursor+1` |
| Space **after** the separator is allowed | same loop | `%player_display name%` is a valid request with params `display name` |
| No `_` at all ⇒ literal passthrough | `CharsReplacer.java:109-114` | `%foo%`, `%%`, `{foo}` are untouched |
| Identifier is lowercased for lookup, params are not | `:116-127` | `%PLAYER_name%` works; params keep case (`has_permission_essentials.fly`) |
| `null` result ⇒ the placeholder is re-emitted literally | `:130-136` | Unknown identifier, or a handled expansion returning `null` |
| Empty string result ⇒ replaced with empty | same branch | Distinguishing `Some("")` from `None` is mandatory |
| Replacements are **not** re-scanned | `:130-140` | Nesting is a caller concern (TAB's `replace_*` does it explicitly) |
| Parameters may be empty (trailing `_`) | `:119-121` | `%server_%` → `params = ""` |
| Empty identifier (`%_x%`) is looked up as `""` | `:116` | Registry lookup misses; literal restored |
| Unmatched tail (`abc%def`) is emitted verbatim | `:71-74` | No truncation, no error |

Bracket closure is the same algorithm with `{`/`}` (`Closure.BRACKET`, `replacer/Replacer.java:37-45`);
there is **no** bracket relational form.

`containsPlaceholders` / `containsBracketPlaceholders` are cheap presence checks, not validators:
they require two `%` (or `{` then `}`) characters anywhere (`PlaceholderAPI.java:286-310`).

---

## 4. Relational placeholders

Implemented separately and only for the percent closure (`PlaceholderAPI.java:184-209`):

* Pattern `[%](rel_)([^%]+)[%]` (`:48-49`).
* After stripping `rel_`, the *first* `_` splits identifier and params; `index <= 0` skips the
  candidate (`:189-193`). So `%rel_foo%` never resolves (no separator) and stays literal.
* Identifier is lowercased; params keep their case (`:195-196`).
* Only expansions that implement `Relational` participate; others leave the literal untouched
  (`:198-201`).
* `%rel_x_y%` in a non-relational `setPlaceholders` call is treated as identifier `rel`, params
  `x_y` — harmless only because no expansion is named `rel` (`:116` normal path).
* The implementation mutates the accumulated string with
  `text.replaceAll(Pattern.quote(match), Matcher.quoteReplacement(value))` (`:207`). That replaces
  **every** occurrence of the literal in the text *including occurrences inside earlier
  substitution results*. Sunrise will implement index-tracked replacement instead and record the
  divergence (it cannot change any well-formed expansion output).

Relational placeholders require two **online** players upstream (`Player` parameters on the public
API). The Rust API models that as `on_relational(&PlayerSnapshot, &PlayerSnapshot, params)`.

---

## 5. Expansion contract and lifecycle

`PlaceholderExpansion` (`expansion/PlaceholderExpansion.java`):

* Required: `getIdentifier` (`:60`), `getAuthor` (`:68`), `getVersion` (`:76`).
* Defaults: `getName` = identifier (`:80-82`); `getPlaceholders` = empty list (`:104`), used for
  tab completion and `/papi info`; `getRequiredPlugin` = null (`:94`); `persist` = false
  (`:116`).
* `canRegister` requires the plugin named by `getRequiredPlugin` to be present (`:138-141`).
* Capability interfaces:
  * `Relational#onPlaceholderRequest(one, two, params)` (`expansion/Relational.java:31`).
  * `Taskable#start/#stop` — called after successful (un)registration
    (`LocalExpansionManager.java:302-304`, `:331-333`).
  * `Cacheable#clear` — called on unregister (`:335-337`).
  * `Cleanable#cleanup(Player)` — called for every expansion on `PlayerQuitEvent` (`:465-474`).
  * `Configurable#getDefaults` — merged into `expansions.<identifier>.*` **before** registration;
    `null` values delete keys (`:231-261`).
  * `VersionSpecific#isCompatibleWith` — gate before registration (`:263-270`). Deprecated.
* `PlaceholderHook#onRequest(OfflinePlayer, params)` is the entry point; the default forwards to
  `onPlaceholderRequest(player, params)` only when the player is online, otherwise `null`
  (`PlaceholderHook.java:29-38`). The `Player` expansion overrides `onRequest` directly so it can
  serve offline targets (`PlayerExpansion.java:154-160`).
* `equals` is final and compares identifier + author + version (`PlaceholderExpansion.java:395-410`).
  Rust keys by identifier; identity comparison is unnecessary (platform divergence).

---

## 6. Registry rules (`LocalExpansionManager`)

Registration (`:218-313`):

1. `canRegister()` gate (`:221-223`).
2. **External** expansion whose identifier already exists is rejected (`:225-229`); an internal
   expansion may replace an existing entry.
3. `Configurable` defaults are written into the plugin config (`:231-261`).
4. `VersionSpecific` gate (`:263-270`).
5. If an entry exists, it is unregistered first; failure aborts (`:272-275`).
6. Cancellable `ExpansionRegisterEvent` (`:277-284`).
7. Insert under `expansionsLock` (`:286-292`).
8. If the expansion implements `Listener`, register its events (`:294-296`).
9. `Taskable#start` after insertion (`:302-304`).

Unregistration (`:320-346`): remove by lowercased identifier, fire `ExpansionUnregisterEvent`,
unregister listeners, `Taskable#stop`, `Cacheable#clear`.

Reload (`PlaceholderAPIPlugin.reloadConf`, `PlaceholderAPIPlugin.java:206-219`): unregister all
**non-persistent** expansions (`LocalExpansionManager.java:388-397`), reload config, re-register,
reload the cloud catalogue. `persist = true` is the only way for an expansion to survive.

Other invariants:

* Identifiers are case-insensitive everywhere (`:136-139`, `:218`).
* `getIdentifiers`/`getExpansions` return immutable snapshots taken under the lock (`:118-134`).
* `findExpansionByName` is a linear case-insensitive scan (`:143-158`).
* Missing required plugin ⇒ unregister when that plugin disables (`:476-489`).
* Terminal state: none. Expansions can be re-registered; nothing caches a negative lookup.

---

## 7. Configuration

Shipped schema (`src/main/resources/config.yml`):

```yaml
check_updates: true
cloud_enabled: true
cloud_sorting: "name"
boolean:
  'true': 'yes'
  'false': 'no'
date_format: MM/dd/yy HH:mm:ss
detect_malicious_expansions: true
use_adventure_provided_replacer: false
debug: false
```

Notes:

* Accessors live in `configuration/PlaceholderAPIConfig.java:27-101`. `booleanTrue/False` default
  to `"true"`/`"false"` in code even though the shipped file uses `yes`/`no`.
* `cloud_sorting` parses to `ExpansionSort` (`NAME`, `AUTHOR`, `LATEST`); an invalid value yields
  `Optional.empty()` and callers skip sorting rather than fail (`PlaceholderAPIConfig.java:61-73`).
* `date_format` is validated lazily; an invalid pattern logs a warning and falls back to
  `MM/dd/yy HH:mm:ss` (`PlaceholderAPIPlugin.java:104-113`). It must be a **Java**
  `SimpleDateFormat` pattern.
* `expansions.<identifier>.*` is the per-expansion section read by
  `PlaceholderExpansion#getString/getInt/getBoolean/...` (`PlaceholderExpansion.java:204-330`).
* `use_adventure_provided_replacer` is exposed by two accessors
  (`PlaceholderAPIConfig.java:57`, `:94`) but **has no call site** in 2.12.4-DEV — verified by
  `grep -rn "useAdventure" src/main/java`. Dead knob upstream; do not port it as behaviour.

---

## 8. Formatting and time utilities

| Utility | Anchor | Semantics |
| --- | --- | --- |
| `Msg.color` | `util/Msg.java:83-85` | `ChatColor.translateAlternateColorCodes('&', text)`: `&0-9a-fk-or` and `&#RRGGBB`-style hex are **not** handled here (Bukkit's translator handles `&x` sequences only) |
| `Format.tablify` | `util/Format.java:32-70` | Column padding from the widest cell; `LEFT` left-aligns, `RIGHT` prepends two spaces and trims them |
| `TimeUtil.getTime` | `util/TimeUtil.java:60-88` | `#d #h #m #s`, zero units omitted, `""` for 0 |
| `TimeUtil.getRemaining` | `util/TimeUtil.java:34-56` | `DAYS`/`HOURS`/`MINUTES`/`SECONDS` component of a second count |
| `TimeFormat` | `util/TimeFormat.java:20-25` | enum used by `getRemaining` |
| `Server` `TimeFormatter` | `Server-Expansion/.../util/TimeFormatter.java:86-121` | `#w #d #h #m #s` with **configurable suffixes**; weeks supported |
| Java date patterns | `PlaceholderAPIPlugin.java:104-113`, `Server` `TimeFormatter.java:41-70` | `SimpleDateFormat`/`DateTimeFormatter` patterns, locale + zone configurable |

---

## 9. Command surface

Router: `commands/PlaceholderCommandRouter.java:50-56` registers `help`, `info`, `list`, `dump`,
`ecloud`, `parse`, `reload`, `version`, `register`, `unregister`. Aliases live in each command's
constructor; permission is `placeholderapi.<label>` (`PlaceholderCommand.java:46-52`), overridable
via `setPermission`. No args ⇒ runs `version` (`PlaceholderCommandRouter.java:73-80`).

| Command | Anchor | Behaviour |
| --- | --- | --- |
| `parse <me|--null|player> <message…>` | `CommandParse.java:103-140` | resolves with percent closure, sends to sender |
| `bcparse` | same | resolves then `Bukkit.broadcastMessage` |
| `cmdparse` | same | resolves then `Bukkit.dispatchCommand(sender, …)` |
| `parserel <one> <two> <message…>` | `CommandParse.java:142-197` | both targets must resolve **online**, relational resolution |
| `list` | `CommandList.java:39-56` | sorted identifiers, 10 per line, header count |
| `info <id>` | `CommandInfo.java:36-90` | name/status/author/version/required plugin + `getPlaceholders()` |
| `reload` | `CommandReload.java:36-44` | anti-malware check first, then full reload |
| `version`, `help` | `CommandVersion.java:39-51`, `CommandHelp.java:38-66` | static text |
| `register <file>`, `unregister <id>` | `CommandExpansionRegister.java`, `CommandExpansionUnregister.java` | jar path based upstream; Rust equivalent is identifier-based because there are no jars |
| `dump` | `CommandDump.java:79-213` | builds diagnostics and POSTs to a paste service |
| `ecloud …` | `CommandECloud.java` + `commands/impl/cloud/*` | catalogue list/download/refresh/status/update/info/placeholders |

`parse` targets: `me` requires a player sender, `--null` passes no player, anything else is
resolved online-first then offline (`CommandParse.java:118-136`); `parserel` has no `--null`.

Completion for `%identifier_…` offers `getPlaceholders()` of the matched expansion plus cloud
entries (`CommandParse.java:232-257`).

---

## 10. Dump and eCloud

* Dump payload (`CommandDump.java:126-212`): generated timestamp (UTC, `LONG` locale `en_US`),
  plugin version, sorted expansion list with author/version, expansion jar filenames, server
  version string, JVM version, sorted plugin list. Upload is a plain `POST` to a paste endpoint
  (`:104-124`) and returns a key. **Sunrise: build the payload, never upload.**
* Cloud catalogue (`expansion/manager/CloudExpansionManager.java:82-90`): JSON map keyed by name,
  fields `name/author/latest_version/description/source_url/dependency_url/last_update/
  ratings_count/average_rating/placeholders/versions[]` (`expansion/cloud/CloudExpansion.java`).
  Sorting: `NAME`, `AUTHOR`, `LATEST` = `last_update` descending
  (`configuration/ExpansionSort.java:30-46`). Cached as JSON in the plugin data folder; download
  writes a `.jar` and refuses unverified expansions (`CloudExpansionManager.java:276-300`).
* Update check compares `latest_version` against the registered expansion version and flags
  `shouldUpdate` (`LocalExpansionManager.java:306-313`).
* **Anti-malware check** (`util/ExpansionSafetyCheck.java:40-95`): fetch SHA-256 list from
  `https://check.placeholderapi.com`, hash every jar in `expansions/`, and **shut the server down**
  on a match. This exists because PAPI executes third-party jars. Sunrise loads code through the
  signed mod registry, so the equivalent control is mod provenance, not jar hashing.

---

## 11. First-party expansion inventory

Exact identifier and key surface below; key lists were extracted from `case "…"` labels and
`startsWith/equals` comparisons.

### 11.1 `player` (identifier `player`, v2.0.9, 118 case labels)

`Player-Expansion/.../PlayerExpansion.java`. Overrides `onRequest`, not `onPlaceholderRequest`, so
it serves **offline** players; returns `""` when the target is null (`:100-111`). No
`getPlaceholders()` override. Configurable defaults (`:81-98`):
`ping_color.{high,medium,low}`, `ping_value.{medium,high}`, `direction.{north,…,north_west}`.

Groups:

* Identity/offline: `name`, `uuid`, `has_played_before`, `online`, `is_whitelisted`, `is_banned`,
  `is_op`, `first_played`/`first_join`, `first_played_formatted`/`first_join_date`,
  `last_played`/`last_join`, `last_played_formatted`/`last_join_date`, `bed_{x,y,z,world}`.
* Inline targeted: `ping_<player>`, `colored_ping_<player>` (resolved **before** the null check;
  unknown target ⇒ `"0"`).
* Locale: `locale`, `locale_country`, `locale_display_country`, `locale_display_name`,
  `locale_short`.
* Location: `world`, `world_type`, `server`, `servername`, `x`, `x_long`, `y`, `y_long`, `z`,
  `z_long`, `yaw`, `pitch`, `direction`, `direction_xz`, `biome`, `biome_capitalized`,
  `light_level`, `block_underneath`, `compass_{x,y,z,world}`.
* Vitals/state: `health`, `health_rounded`, `health_scale`, `has_health_boost`, `health_boost`,
  `max_health`, `max_health_rounded`, `absorption`, `food_level`, `saturation`, `air`,
  `remaining_air`, `max_air`, `exp`, `current_exp`, `total_exp`, `exp_to_level`, `level`,
  `last_damage`, `no_damage_ticks`, `max_no_damage_ticks`, `sleep_ticks`, `ticks_lived`,
  `seconds_lived`, `minutes_lived`, `time`, `time_offset`, `world_time`, `world_time_12`,
  `world_time_24`, `weather_duration`, `thunder_duration`.
* Inventory: `item_in_hand`, `_name`, `_data`, `_durability`; `item_in_offhand*`; `armor_{helmet,
  chestplate,leggings,boots}_{name,data,durability}`; `empty_slots`, `has_empty_slot`;
  `item_in_hand_level_<enchant>`, `item_in_offhand_level_<enchant>`.
* Permissions/potions/flags: `has_permission_<node>`, `has_potioneffect_<effect>`, `gamemode`,
  `displayname`/`list_name`/`custom_name`, `ip` (**privacy-sensitive, off by default in Sunrise**),
  `allow_flight`, `can_pickup_items`, `is_flying`, `is_sleeping`, `is_sneaking`, `is_sprinting`,
  `is_leashed`, `is_inside_vehicle`, `is_conversing`, `is_dead`, `fly_speed`, `walk_speed`.

### 11.2 `server` (identifier `server`, `ServerExpansion.java`, 19 case labels)

`online`, `max_players`, `unique_joins`, `name`, `variant`, `version`, `build`,
`version_build`, `version_full`, `ram_{used,free,total,max}` (MB), `tps`, `uptime`,
`total_chunks`, `total_living_entities`, `total_entities`, `has_whitelist`, plus families:

* `online_<world>`, `online_<world_type>`
* `tps_<1|5|15|one|five|fifteen>[_colored|_percent|_percent_colored]`, `tps_percent`
* `time_<pattern>`, `countdown_<date>`, `countup_<date>` with bracket placeholders resolved in
  the argument first (`TimeFormatter.calculateTimeBetween`, `:130-190`)
* `tps` with no args joins the three samples with `§7, `.

TPS formatting (`util/TpsFormatter.java:52-76`): round then clamp to 20.0; prefix `*` when the
sample was `> 20.0`; color thresholds `> 18.0` high, `> 16.0` medium, else low; percent =
`round(100/20*tps)` clamped to 100.

### 11.3 `vault` (identifier `vault`, v1.8.3, requires plugin `Vault`)

`Vault-Expansion/.../VaultExpansion.java`. `canRegister` succeeds when **either** economy or
permission hook is ready (`:56-59`). Defaults: suffix map `k/M/B/T/Q` under `formatting.*`.

Economy (`EconomyHook.java:96-129`):

* `eco_balance` → `max(2, fractionalDigits)` decimals, no grouping
* `eco_balance_<n>dp` → `<n>` decimals; non-numeric `n` yields `"<n> is not a valid number"`
* `eco_balance_fixed` → integer (`DecimalFormat "#"`)
* `eco_balance_commas` → `#,###`
* `eco_balance_formatted` → 3-significant-digit suffix form (`1200 → 1.2K`, `1000 → 1K`),
  negative sign preserved, `Long.MIN_VALUE` special-cased (`:60-94`)
* unknown `eco_*` ⇒ `null` (literal)

Permissions (`PermissionHook.java:96-190`): `group` (lowercased) and `rank` (capitalized) primary
group; `groups`; `rankprefix_<n>` / `ranksuffix_<n>` walk groups from 1-based index until a
non-empty prefix/suffix; `groupprefix_<group>` / `groupsuffix_<group>`; `playerprefix` /
`playersuffix`; `hasgroup_<group>`; `inprimarygroup_<group>`; `haspermission_<node>`.
Empty metadata ⇒ `""`; invalid index ⇒ `"Invalid number <n>"`.

### 11.4 `essentials` (identifier `essentials`, v2.0.0, requires plugin `Essentials`, 41 case labels)

`Essentials-Expansion/.../EssentialsExpansion.java`. Defaults include its own suffix map
(`k/m/b/t/q`, lowercase) and `baltop.refresh = 5s`; `Taskable#start` schedules the baltop cache.

Verified surface of **2.0.0**:

* Economy: there is **no** top-level `%essentials_balance%` in this version. Money is only exposed
  through `baltop_<balance|player|player_stripped>_<0-based rank>`; the balance variants are
  `baltop_balance_<rank>`, `baltop_balance_fixed_<rank>`, `baltop_balance_commas_<rank>`,
  `baltop_balance_formatted_<rank>` (suffix form, 2 fraction digits), plus `baltop_rank`, which
  returns the player's **1-based** position on the board, or `""` when absent
  (`:206-252`, `:434-447`). Out-of-range index ⇒ `"0"`; unparsable ⇒ `"Invalid rank"`.
* State: `afk`, `afk_reason` (colour-translated), `afk_player_count`, `vanished`, `godmode`,
  `fly`, `is_pay_enabled`, `is_teleport_enabled`, `is_clearinventory_confirm`,
  `is_pay_confirm`, `muted`/`is_muted`, `muted_time_remaining`, `msg_ignore`, `pm_recipient`,
  `nickname`, `nickname_stripped`, `safe_online` (hidden users excluded), `tp_cooldown`,
  `unique` (total known users), `geolocation` (privacy-sensitive).
* Homes: `home_total`, `home_max`, `home_has_<name>`, `home_name_<index>`, and
  `home_<name|index>_<w|world|x|y|z>` with `#,###` coordinate formatting; bad index/name ⇒
  `"Invalid home"` (`:380-408`).
* Kits: `kit_last_use_<name>`, `kit_is_available_<name>`, `kit_time_until_available_<name>`
  (with `raw_` prefix returning milliseconds), `kit_has_<name>` = permission check
  (`:321-379`). Unknown kit ⇒ `"Invalid kit name"`.
* World/date: `world_date` uses the Essentials locale's `DateFormat.MEDIUM` over
  `DescParseTickFormat.ticksToDate`; `world_time`/`world_time_24` use Essentials' own
  `format12/format24` helpers (`:311-314`).
* Misc: `worth`, `worth_<material>`, `jailed`, `jailed_time_remaining` (`:410-432`).
* Booleans are rendered through `PlaceholderAPIPlugin.booleanTrue/False` (`:255-261`).

### 11.5 `tab` bridge (identifier `tab`, `persist = true`, 17 advertised placeholders)

`upstream-tab/bukkit/.../features/BukkitTabExpansion.java:40-56`:

`tabprefix`, `tabsuffix`, `tagprefix`, `tagsuffix`, `customtabname`, `tabprefix_raw`,
`tabsuffix_raw`, `tagprefix_raw`, `tagsuffix_raw`, `customtabname_raw`, `scoreboard_name`,
`scoreboard_visible`, `bossbar_visible`, `nametag_visibility`, `replace_<placeholder>`,
`placeholder_<placeholder>`, plus relational `replace_*`.

`replace_<text>` resolves the inner text through **PlaceholderAPI** and then TAB's replacement map
to a fixpoint (`:83-99`); `placeholder_<ph>` routes to TAB's own placeholder engine
(`:100-107`). Relational form passes viewer/target (`:113-145`). Guards: missing player ⇒
`"<Player cannot be null>"`, TAB-unloaded ⇒ `"<Player is not loaded>"`. This is the one expansion
that **must** have nested resolution and a cycle budget.

---

## 12. Platform-only mechanisms (do not port 1:1)

| Upstream | Why Sunrise differs | Ledger status |
| --- | --- | --- |
| Jar discovery + class loading (`LocalExpansionManager.java:406-464`) | No JVM; code arrives through the signed mod registry | `platform` |
| Bukkit `Listener` registration for expansions | Mod events are service-driven | `platform` |
| `ExpansionRegisterEvent`/`ExpansionUnregisterEvent` cancellation | Rust hook point: pre-register guard + events | `platform` (model as callbacks) |
| Paste upload (`CommandDump.java:104-124`) | No third-party upload; dump stays local/log | `platform` |
| eCloud jar download (`CloudExpansionManager.java:276-300`) | Mod distribution handles artifacts | `platform` |
| Malware SHA-256 list + auto shutdown (`ExpansionSafetyCheck.java`) | Provenance/signature model instead | `platform` |
| `equals` by identifier+author+version | Registry keyed by identifier | `platform` |
| Adventure-provided replacer flag | No call sites upstream; drop | `platform` |
| Folia/Paper/Bukkit schedulers (`scheduler/**`) | Sunrise has its own tick loop | `platform` |
| `&#RRGGBB` / MiniMessage | Already owned by `sunrise-tab`'s formatter, not PAPI core | out of scope |

---

## 13. Deliberate divergences for Sunrise

1. **No JVM/Bukkit types.** Public API takes `PlayerSnapshot`/`ServerSnapshot`/`PlayerRef`, not
   `OfflinePlayer`.
2. **Deterministic time.** `PlaceholderContext.now_unix` is injected; no wall-clock reads inside
   expansions except `PlaceholderContext::new`.
3. **Bounded nesting.** Upstream leaves recursion to callers; the engine exposes a depth budget
   (default 10, matching TAB's `DEFAULT_MAX_NESTING_DEPTH`) and a `NestingDepthExceeded` error.
4. **Relational text replacement** is index-based, not `replaceAll` over accumulated output.
5. **External duplicate identifiers are rejected** exactly as upstream; internal registrations may
   replace. Reload unregisters only non-persistent expansions.
6. **`%player_ip%`** stays declared but resolves to `""` unless the server config opts in — upstream
   leaks player IPs to any placeholder consumer.
7. **Colour translation** (`&a`, `&l`, …) is implemented once in `msg.rs`; hex/MiniMessage stay in
   `sunrise-tab`'s formatter to avoid two competing syntaxes.
8. **eCloud** keeps the model, sorting and local cache so `/papi ecloud list|info` parse tests and
   tooling stay compatible, but the default build performs no HTTP and no installs.

---

## 14. Parity traps checklist

- `Some("")` vs `None` — the single most common source of behavioural drift.
- Space-before-underscore invalidation, including the `cursor = start + 1` rescan.
- Literal restoration keeps the **original** identifier casing.
- `%rel_foo%` never resolves; `%rel_foo_bar%` splits at the first `_`.
- Identifier lookup is ASCII/locale-ROOT lowercase; params are untouched.
- Replacements are not rescanned by the engine.
- `tps` caps at 20 but stamps `*` when the raw sample exceeded 20.
- Vault `formatted` uses 3 significant digits, not fixed decimals; `Long.MIN_VALUE` guard.
- Vault balance decimals = `max(2, fractionalDigits)`.
- Essentials baltop indices are **0-based** and `rank` is separate.
- Java date patterns (`MM/dd/yy HH:mm:ss`) are not chrono/strftime patterns.
- `boolean.true`/`boolean.false` configurable strings affect every boolean placeholder.
- Expansion `persist()` survives `/papi reload`; everything else is torn down and rebuilt.
- Dump lists expansions sorted by identifier **and** author.
