# Port a mod from Skyrim LE to SSE

CAO processes a mod directory in place. Keep a backup and test the result; asset conversion does not
necessarily convert a plugin.

## Prepare a profile

Use a profile whose `target_game` is `"sse"`. To make a dry-run preview, set `dry_run` to `true` in
the JSON profile and run:

```sh
Cathedral_Assets_Optimizer --cli --json sse-profile.json "/path/to/Mod"
```

Review the console output and `cao.log`. A dry run is a preview, not a backup. When the planned work
looks right, set `dry_run` to `false` and run the same command again. See the [command-line guide](user-guide.md)
for profile fields and the [patterns guide](patterns.md) for per-file settings.

If the profile has no `bsa_operation`, CAO processes loose assets without creating or extracting
archives. Set `bsa_operation` to `"create"` or `"extract"` only when that operation is intended.

## Handle plugins separately

Asset conversion does not necessarily convert a mod's plugin. If the plugin needs to be resaved for
SSE, use the SSE Creation Kit and the masters required by that plugin. Follow current installation
instructions for Creation Kit fixes, such as [CK Fixes](https://www.nexusmods.com/skyrimspecialedition/mods/20061)
or the [Multiple Masters fix](https://www.nexusmods.com/skyrimspecialedition/mods/2786).

After processing, test the mod in game. Use xEdit to inspect plugin warnings or errors and follow a
current modding guide before making further changes. Cleaning a plugin is not required for every mod.
