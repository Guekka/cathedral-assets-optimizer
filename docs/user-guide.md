# CAO command-line guide

CAO modifies the selected mod directory in place, so keep a backup or use a working copy before
running an operation that changes files.

Launching without arguments opens a small confirmation dialog. Accepting runs the current working
directory with CAO's built-in default FNV profile. The dialog is intentionally temporary: it does not
select another folder or edit profile settings. Use `--cli` on headless systems or use the CLI for
saved/JSON profiles and explicit paths.

## Run a saved profile

Use `--cli`, a profile name, and optionally one or more mod-directory paths:

```sh
Cathedral_Assets_Optimizer --cli SSE
Cathedral_Assets_Optimizer --cli SSE "/mods/Mod A" "/mods/Mod B"
```

With no directory arguments, CAO uses the profile's saved `input_path` and `optimization_mode`. When
directories are provided, each is processed independently as a single mod; the profile's input path
and several-mod mode are ignored.

Named profiles are read from `settings.json` under the platform configuration directory. Existing
settings files from earlier CAO versions are accepted; their unused GUI fields are ignored.

## Run a JSON profile

Use `--json` to read a profile file instead of the saved settings:

```sh
Cathedral_Assets_Optimizer --cli --json profile.json
Cathedral_Assets_Optimizer --cli --json profile.json "/mods/My Mod"
```

The profile uses CAO's existing JSON format. It includes fields such as `target_game`, `input_path`,
`dry_run`, `bsa_operation`, `base_per_file_settings_`, and `per_file_settings_`. For example, the
per-file list can select texture, NIF, and HKX operations and pattern matching rules. A JSON profile
can be edited directly with a text editor. See [patterns](patterns.md) for rule ordering and matching.

Use `dry_run: true` to log planned operations without writing optimized assets. Dry runs are previews,
not backups.

## BSA operations

Set `bsa_operation` in the profile to `"create"` or `"extract"`; use `null` for no archive operation.
Creation uses the selected game's archive policy and may remove files successfully packed into a BSA
when `bsa_remove_files` is enabled. Extraction removes each archive after successful extraction and
does not overwrite existing loose files. Other profile flags control compression, dummy plugins, and
override markers.

## Logs and converter files

CAO writes timestamped output to the console and rotates `cao.log` files under the platform's state
directory. HKX conversion also requires the appropriate Havok converter files in a `data` directory
under the process's current working directory.

When arguments are supplied, include `--cli`; otherwise CAO asks whether to run the current folder with
the default profile.
