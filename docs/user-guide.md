# CAO user guide

CAO processes Bethesda mod assets in place. Use a backup or working copy for important files; a
preview is not a backup.

## Desktop UI

Launch CAO without arguments to open the desktop workflow. The **Quick tasks** workspace offers
recommended Skyrim asset preparation plus BSA extraction and creation. **Customize** exposes saved
profiles, operation settings, file rules, and the profile manager. Quick tasks use a separate Skyrim
LE/SSE target-game selector; Customize uses the selected profile's game.

Input path and one/several-mod scope are shared across profiles. For several mods, choose a parent
folder and CAO includes the checked direct child folders. The selected profile keeps reusable
operation and file-rule settings; changing profiles does not replace the input path or scope.

CAO shows two different previews:

- **File preview:** counts supported files and examples, and explains the first matching file rule.
- **Processing preview:** lists planned processing actions and side effects without changing files.

Use **Preview** to inspect planned operations without writing files. The preview/progress window opens
immediately and builds the read-only simulation in the background, showing scan progress as it works.
**Run** applies changes after showing a final review of the task, selected folders, settings, and side
effects. The separate preview/progress window can be reopened from the main window while a job is busy;
**Stop run** asks CAO to finish the current file or archive safely, then reports partial results.

The Customize BSA settings include a per-profile maximum archive size in MiB. Zero uses the selected
game's default. Archives are verified before loose source files are removed or override markers are
created; rejected archives are reported in the run results and their loose sources are preserved.
Quick Create BSAs preserves loose files by default. If removal is enabled, CAO asks for confirmation.
Extraction keeps existing loose files rather than overwriting them and removes each source archive
only after successful extraction.

## Command-line guide

Use `--cli` on headless systems or to run saved/JSON profiles with explicit paths.

## Run a saved profile

Use `--cli`, a profile name, and optionally one or more mod-directory paths:

```sh
Cathedral_Assets_Optimizer --cli SSE
Cathedral_Assets_Optimizer --cli SSE "/mods/Mod A" "/mods/Mod B"
```

With no directory arguments, CAO uses the shared `run_context` input path and scope. When directories
are provided, each is processed independently as a single mod; the shared input path and several-mod
scope are ignored. Legacy `input_path`, `optimization_mode`, and `dry_run` fields remain in the active
profile as a compatibility mirror for older CAO versions.

Named profiles are read from `settings.json` under the platform configuration directory. Existing
settings without `run_context` migrate the selected profile's legacy input path, scope, and dry-run
values on read. The new shared context is written at settings level and mirrored into the active
profile when saved, preserving a rollback path.

## Run a JSON profile

Use `--json` to read a profile file instead of the saved settings:

```sh
Cathedral_Assets_Optimizer --cli --json profile.json
Cathedral_Assets_Optimizer --cli --json profile.json "/mods/My Mod"
```

The profile uses CAO's existing JSON format. It includes fields such as `target_game`, `bsa_operation`,
`bsa_max_size_mb`, `base_per_file_settings_`, and `per_file_settings_`. Legacy `input_path`,
`optimization_mode`, and `dry_run` remain accepted for compatibility. A JSON profile can be edited
directly with a text editor. See [patterns](patterns.md) for rule ordering and matching.

For command-line processing, use `dry_run: true` in a JSON profile to report planned operations without
writing optimized assets. Desktop **Preview** is always read-only; **Run** is the action that applies
changes. Neither is a backup.

## BSA operations

Set `bsa_operation` in the profile to `"create"` or `"extract"`; use `null` for no archive operation.
Creation uses the selected game's archive policy and the profile's `bsa_max_size_mb` override (`0`
uses the game default). Archives are verified before source files are removed or override markers are
created. Extraction removes each archive after successful extraction and does not overwrite existing
loose files. Other profile flags control compression, dummy plugins, and override markers.
Dummy-plugin cleanup uses the existing size-based identification rule; an unrelated plugin with the
same size as CAO's dummy plugin may also be removed. The processing preview calls out dummy-plugin
maintenance before a run.

## Logs and converter files

CAO writes timestamped output to the console and rotates `cao.log` files under the platform's state
directory. HKX conversion also requires the appropriate Havok converter files in a `data` directory
under the process's current working directory.

When arguments are supplied, include `--cli`; launching without arguments opens the desktop UI.
