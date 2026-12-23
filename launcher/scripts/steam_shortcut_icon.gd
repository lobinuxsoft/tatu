class_name SteamShortcutIcon
extends RefCounted
## Puts a GOG/non-Steam shortcut's icon in Steam (#420) — the one art slot
## `SteamCefClient.set_custom_artwork` can't carry (see `SteamShortcuts.
## ART_TYPES`: asset type 4 overwrites the landscape grid). Same mechanism
## CapyDeploy uses (crates/steam/src/shortcuts.rs `save_icon` +
## `set_shortcut_icon`, agent-tauri handlers/artwork.rs
## `apply_shortcut_icon`): the image goes into Steam's own art folder as
## `config/grid/<steam appid>_icon.<ext>` and the shortcut's `icon` field in
## `config/shortcuts.vdf` points at it.
##
## Steam keeps its own copy of every shortcut in memory and rewrites
## `shortcuts.vdf` from it whenever a shortcut changes (another
## AddShortcut, a play session's LastPlayTime). A file-only edit would be
## lost on the next such write, so `apply_icons` ALSO tells the running
## client through CDP (`SteamClient.Apps.SetShortcutIcon`) and only patches
## the file when Steam hasn't already written the path there itself.
##
## The binary VDF is never rebuilt: `with_icon` splices the one string it
## changes, so every other shortcut and field stays byte-for-byte as Steam
## wrote it.

const ICON_EXTENSIONS := ["png", "jpg", "jpeg", "ico", "webp"]

## Steam flushes a brand-new shortcut to `shortcuts.vdf` a little after
## AddShortcut returns — CapyDeploy's own `ICON_RETRIES`/`ICON_RETRY_BASE`
## (5 tries, 1s doubling) for the same race.
const RETRIES := 5
const RETRY_BASE_SECONDS := 1.0

const _TYPE_MAP := 0x00
const _TYPE_STRING := 0x01
const _TYPE_INT32 := 0x02
const _TYPE_FLOAT32 := 0x03
const _TYPE_POINTER := 0x04
const _TYPE_WSTRING := 0x05
const _TYPE_COLOR := 0x06
const _TYPE_UINT64 := 0x07
const _TYPE_END := 0x08
const _TYPE_INT64 := 0x0A

## `assets/<app_id>/icon.<ext>` on the cartridge, written by
## `save_selected_artwork_sync` (artwork_search.rs's `icon` slot). Empty when
## the app has no icon.
static func cartridge_icon(cartridge_root: String, app_id: int) -> String:
	var dir := cartridge_root.path_join("assets").path_join(str(app_id))
	for ext in ICON_EXTENSIONS:
		var candidate := dir.path_join("icon.%s" % ext)
		if FileAccess.file_exists(candidate):
			return candidate
	return ""

## `icon=<file>:<md5>` — content, not modification time, same reasoning as
## `SteamShortcuts._art_signature`. Empty when there is no icon.
static func signature(icon_path: String) -> String:
	if icon_path.is_empty():
		return ""
	return "icon=%s:%s" % [icon_path.get_file(), FileAccess.get_md5(icon_path)]

## Sets the icon of every `{"steam_app_id": int, "icon": String}` in
## `pending` and returns the `steam_app_id`s that ended up with the icon in
## `shortcuts.vdf`. Runs once, after every shortcut of the batch exists:
## each AddShortcut makes Steam rewrite the whole file from memory, so an
## icon patched in between could be dropped by the very next app's
## shortcut. A shortcut that still isn't on disk after `RETRIES` tries is
## left out of the result (its icon file stays in the grid folder) and
## gets another try on the next "Add Cartridge".
static func apply_icons(client: SteamCefClient, steam_dir: String, pending: Array) -> Array:
	var done: Array = []
	if steam_dir.is_empty() or pending.is_empty():
		return done
	var targets := {}
	for item in pending:
		var steam_app_id := int((item as Dictionary).get("steam_app_id", 0))
		var icon_src := String((item as Dictionary).get("icon", ""))
		if steam_app_id != 0 and not icon_src.is_empty():
			targets[steam_app_id] = {"src": icon_src, "path": "", "told_steam": false}

	for attempt in RETRIES:
		for steam_app_id in targets.keys():
			var target: Dictionary = targets[steam_app_id]
			var vdf_path := find_shortcuts_file(steam_dir, steam_app_id)
			if vdf_path.is_empty():
				continue
			if String(target["path"]).is_empty():
				var grid_dir := vdf_path.get_base_dir().path_join("grid")
				target["path"] = install_icon_file(grid_dir, steam_app_id, String(target["src"]))
				if String(target["path"]).is_empty():
					targets.erase(steam_app_id)
					continue
			var icon_path := String(target["path"])
			if not bool(target["told_steam"]):
				# Best effort: an older/newer client without this call just
				# throws, `_evaluate` logs it, and the file patch below still
				# lands (until Steam's next rewrite of the file).
				await client.set_shortcut_icon(steam_app_id, icon_path)
				target["told_steam"] = true
			if _patch_shortcuts_file(vdf_path, steam_app_id, icon_path):
				done.append(steam_app_id)
				targets.erase(steam_app_id)
		if targets.is_empty():
			break
		if attempt < RETRIES - 1:
			var wait := RETRY_BASE_SECONDS * pow(2.0, attempt)
			await (Engine.get_main_loop() as SceneTree).create_timer(wait).timeout
	for steam_app_id in targets.keys():
		push_warning(
			"Steam shortcut %d never showed up in shortcuts.vdf: icon not set (#420)"
			% steam_app_id
		)
	return done

## `userdata/<account id>/config/shortcuts.vdf` that holds `steam_app_id`.
## Every account folder is checked instead of guessing which one is logged
## in: the shortcut lives in whichever account's file Steam wrote it to.
static func find_shortcuts_file(steam_dir: String, steam_app_id: int) -> String:
	var userdata := steam_dir.path_join("userdata")
	var dir := DirAccess.open(userdata)
	if dir == null:
		return ""
	for account in dir.get_directories():
		var vdf_path := userdata.path_join(account).path_join("config/shortcuts.vdf")
		if not FileAccess.file_exists(vdf_path):
			continue
		var bytes := FileAccess.get_file_as_bytes(vdf_path)
		if _find_entry(bytes, steam_app_id).size() > 0:
			return vdf_path
	return ""

## Copies `icon_src` to `<grid_dir>/<steam_app_id>_icon.<ext>` (Steam's own
## naming for a shortcut icon), removing an older copy with another
## extension so only one icon file per shortcut is left. Returns the new
## file's absolute path, or "" if it couldn't be written.
static func install_icon_file(grid_dir: String, steam_app_id: int, icon_src: String) -> String:
	if DirAccess.make_dir_recursive_absolute(grid_dir) != OK:
		push_warning("Steam icon: could not create %s" % grid_dir)
		return ""
	var ext := icon_src.get_extension().to_lower()
	var target := grid_dir.path_join("%d_icon.%s" % [steam_app_id, ext])
	for other_ext in ICON_EXTENSIONS:
		if other_ext == ext:
			continue
		var stale := grid_dir.path_join("%d_icon.%s" % [steam_app_id, other_ext])
		if FileAccess.file_exists(stale):
			DirAccess.remove_absolute(stale)
	if DirAccess.copy_absolute(icon_src, target) != OK:
		push_warning("Steam icon: could not copy %s to %s" % [icon_src, target])
		return ""
	return ProjectSettings.globalize_path(target)

## True once `vdf_path`'s entry for `steam_app_id` points at `icon_path` —
## either Steam already wrote it after `SetShortcutIcon`, or this wrote it.
## Written next to the real file and renamed over it, so Steam never reads
## a half-written `shortcuts.vdf`.
static func _patch_shortcuts_file(vdf_path: String, steam_app_id: int, icon_path: String) -> bool:
	var bytes := FileAccess.get_file_as_bytes(vdf_path)
	if shortcut_icon(bytes, steam_app_id) == icon_path:
		return true
	var updated := with_icon(bytes, steam_app_id, icon_path)
	if updated.is_empty():
		return false
	var tmp_path := vdf_path + ".tatu-tmp"
	var f := FileAccess.open(tmp_path, FileAccess.WRITE)
	if f == null:
		push_warning("Steam icon: could not write %s" % tmp_path)
		return false
	f.store_buffer(updated)
	f.close()
	if DirAccess.rename_absolute(tmp_path, vdf_path) != OK:
		DirAccess.remove_absolute(tmp_path)
		push_warning("Steam icon: could not replace %s" % vdf_path)
		return false
	return true

## The `icon` field of `steam_app_id`'s entry, "" when it has none, or null
## when the file can't be read or has no such shortcut.
static func shortcut_icon(bytes: PackedByteArray, steam_app_id: int) -> Variant:
	var entry := _find_entry(bytes, steam_app_id)
	if entry.is_empty():
		return null
	var start := int(entry["icon_start"])
	if start < 0:
		return ""
	return bytes.slice(start, int(entry["icon_end"])).get_string_from_utf8()

## `bytes` with `steam_app_id`'s `icon` set to `icon_path` — only that string
## changes (or, for an entry with no `icon` field at all, one field is added
## at the end of the entry). Empty when the file can't be parsed or has no
## such shortcut, so a caller never writes back something it didn't
## understand.
static func with_icon(
	bytes: PackedByteArray, steam_app_id: int, icon_path: String
) -> PackedByteArray:
	var entry := _find_entry(bytes, steam_app_id)
	if entry.is_empty():
		return PackedByteArray()
	var value := icon_path.to_utf8_buffer()
	var out := PackedByteArray()
	var start := int(entry["icon_start"])
	if start >= 0:
		out.append_array(bytes.slice(0, start))
		out.append_array(value)
		out.append_array(bytes.slice(int(entry["icon_end"])))
		return out
	var close := int(entry["end"])
	out.append_array(bytes.slice(0, close))
	out.append(_TYPE_STRING)
	out.append_array("icon".to_utf8_buffer())
	out.append(0)
	out.append_array(value)
	out.append(0)
	out.append_array(bytes.slice(close))
	return out

## Walks `shortcuts.vdf` (`0x00 "shortcuts" { 0x00 "<n>" { fields } ... }`)
## and returns the entry whose `appid` is `steam_app_id`:
## `{"end": <offset of its closing 0x08>, "icon_start": <offset of the icon
## string's first byte, -1 if absent>, "icon_end": <offset of its NUL>}`.
## Empty on no match or on anything that doesn't parse — never a guess.
static func _find_entry(bytes: PackedByteArray, steam_app_id: int) -> Dictionary:
	var wanted := steam_app_id & 0xFFFFFFFF
	if bytes.size() < 2 or bytes[0] != _TYPE_MAP:
		return {}
	var key_end := bytes.find(0, 1)
	if key_end < 0 or bytes.slice(1, key_end).get_string_from_utf8().to_lower() != "shortcuts":
		return {}
	# The whole list is walked even after a match, so a truncated or
	# damaged file is never patched and written back.
	var found := {}
	var pos := key_end + 1
	while pos < bytes.size():
		var type := bytes[pos]
		if type == _TYPE_END:
			return found
		if type != _TYPE_MAP:
			return {}
		var name_end := bytes.find(0, pos + 1)
		if name_end < 0:
			return {}
		var entry := _read_entry(bytes, name_end + 1)
		if entry.is_empty():
			return {}
		if found.is_empty() and int(entry["appid"]) == wanted:
			found = entry
		pos = int(entry["end"]) + 1
	return {}

## One shortcut's fields, starting right after its own `0x00 "<n>" 0x00`.
## Returns `{"end", "appid", "icon_start", "icon_end"}` or empty if the
## entry is malformed.
static func _read_entry(bytes: PackedByteArray, start: int) -> Dictionary:
	var result := {"end": -1, "appid": -1, "icon_start": -1, "icon_end": -1}
	var pos := start
	while pos < bytes.size():
		var type := bytes[pos]
		if type == _TYPE_END:
			result["end"] = pos
			return result
		var key_end := bytes.find(0, pos + 1)
		if key_end < 0:
			return {}
		var key := bytes.slice(pos + 1, key_end).get_string_from_utf8().to_lower()
		var value_start := key_end + 1
		var value_end := _skip_value(bytes, type, value_start)
		if value_end < 0:
			return {}
		if key == "appid" and type == _TYPE_INT32:
			result["appid"] = bytes.decode_u32(value_start)
		elif key == "icon" and type == _TYPE_STRING:
			result["icon_start"] = value_start
			result["icon_end"] = value_end - 1
		pos = value_end
	return {}

## Offset just past the value of a field of `type` starting at `pos`, or -1
## for a truncated file or a type this doesn't know (Steam's own shortcuts
## only use maps, strings and int32s; the rest are here for completeness).
static func _skip_value(bytes: PackedByteArray, type: int, pos: int) -> int:
	var size := bytes.size()
	match type:
		_TYPE_MAP:
			var p := pos
			while p < size:
				var child_type := bytes[p]
				if child_type == _TYPE_END:
					return p + 1
				var key_end := bytes.find(0, p + 1)
				if key_end < 0:
					return -1
				p = _skip_value(bytes, child_type, key_end + 1)
				if p < 0:
					return -1
			return -1
		_TYPE_STRING:
			var end := bytes.find(0, pos)
			return -1 if end < 0 else end + 1
		_TYPE_INT32, _TYPE_FLOAT32, _TYPE_POINTER, _TYPE_COLOR:
			return pos + 4 if pos + 4 <= size else -1
		_TYPE_UINT64, _TYPE_INT64:
			return pos + 8 if pos + 8 <= size else -1
		_TYPE_WSTRING:
			var p := pos
			while p + 1 < size:
				if bytes[p] == 0 and bytes[p + 1] == 0:
					return p + 2
				p += 2
			return -1
	return -1
