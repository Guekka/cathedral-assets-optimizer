# Per-file patterns

Profiles can assign different packing and optimization settings to files by relative path. Patterns
are stored in the ordered `per_file_settings_` array; CAO uses the first match. The profile's
`base_per_file_settings_` is the fallback when no array entry matches.

Each entry contains a `pattern` object:

```json
{"pattern": "textures/*.dds", "type": 0}
```

- `type: 0` treats the string as a glob. `*` matches any number of characters, `?` matches one
  character, and bracket classes such as `[ab]` are supported.
- `type: 1` treats the string as a regular expression. Expressions are case-insensitive and match the
  complete normalized relative path.

For example, to apply a texture setting before the fallback, put its entry first:

```json
"per_file_settings_": [
  {"pattern": {"pattern": "textures/landscape/*.dds", "type": 0}, "pack": true},
  {"pattern": {"pattern": "*", "type": 0}, "pack": true}
]
```

The snippet only illustrates pattern ordering; each entry must also contain the texture, NIF, HKX,
and packing fields required by the CAO profile format. Patterns do not merge settings. A matching
entry supplies that file's full set of per-file settings.
