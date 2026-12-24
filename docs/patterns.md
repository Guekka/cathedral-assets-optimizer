# Per-file patterns

Profiles can assign different packing and optimization settings to files by relative path. Patterns
are stored in the ordered `per_file_settings_` array; CAO uses the first match. The profile's
`base_per_file_settings_` is the fallback when no array entry matches.

In **Customize**, add rules at the top of the list so they take precedence over older rules. A new
rule can copy settings from the default or another rule. Rule names are optional and only affect the
display label.

Each entry contains a `pattern` object. New profiles use string type names; legacy numeric types `0`
and `1` are still accepted.

```json
{"pattern": {"pattern": "textures/*.dds", "type": "wildcard"}}
```

- `type: "wildcard"` treats the string as a glob. `*` matches any number of characters, `?` matches one
  character, and bracket classes such as `[ab]` are supported.
- `type: "regex"` treats the string as a regular expression. Expressions are case-insensitive and match the
  complete normalized relative path.
- `type: "simple"` matches a relative folder and/or file extension without glob syntax. Folder
  matching uses complete path components, includes subfolders, and ignores case; extension matching
  applies to the filename suffix and also ignores case. Optional `name`, `folder`, and `extension`
  fields preserve the rule's display name and conditions.

For example, a named folder-and-extension rule can match DDS files anywhere beneath the interface
texture folder:

```json
{
  "pattern": {
    "pattern": "@simple-rule:18:textures/interface:4:.dds",
    "type": "simple",
    "name": "Interface textures",
    "folder": "textures/interface",
    "extension": ".dds"
  }
}
```

For example, to apply a texture setting before the fallback, put its entry first:

```json
"per_file_settings_": [
  {"pattern": {"pattern": "textures/landscape/*.dds", "type": "wildcard"}, "pack": true},
  {"pattern": {"pattern": "*", "type": "wildcard"}, "pack": true}
]
```

The snippet only illustrates pattern ordering; each entry must also contain the texture, NIF, HKX,
and packing fields required by the CAO profile format. Patterns do not merge settings. A matching
entry supplies that file's full set of per-file settings.
