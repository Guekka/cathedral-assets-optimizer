# CAO user guide

CAO processes Bethesda mod assets in place. Use a backup or working copy for important files; a
preview is not a backup.

## Desktop UI

Launch CAO without arguments to open the desktop workflow. Choose a common task or use the custom
operation controls, select one mod folder or a parent folder containing mod folders, and choose the
target game. When parent-folder scope is enabled, CAO includes the direct child folders listed in the
preview.

CAO shows two different previews:

- **File preview:** counts supported files and examples, and explains the first matching file rule.
- **Processing preview:** lists planned processing actions and side effects without changing files.

Review the input folders, game, operations, and side effects before confirming the run. Creating a
BSA may delete loose files that were successfully packed when that option is enabled. Extracting a
BSA keeps existing loose files rather than overwriting them, and removes each source archive after
successful extraction. Profiles save reusable operation settings and file rules; the current job's
input folder and scope are selected separately.

## Command-line guide

Use `--cli` on headless systems or to run saved/JSON profiles with explicit paths.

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
override markers. Dummy-plugin cleanup uses the existing size-based identification rule; an unrelated
plugin with the same size as CAO's dummy plugin may also be removed. The processing preview calls out
dummy-plugin maintenance before a run.

## Logs and converter files

CAO writes timestamped output to the console and rotates `cao.log` files under the platform's state
directory. HKX conversion also requires the appropriate Havok converter files in a `data` directory
under the process's current working directory.

When arguments are supplied, include `--cli`; launching without arguments opens the desktop UI.
