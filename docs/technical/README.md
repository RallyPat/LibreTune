# Technical Reference

This section provides in-depth technical documentation for LibreTune's core algorithms, data structures, and protocols. It's intended for developers, advanced users, and anyone wanting to understand how LibreTune works under the hood.

## Contents

### Algorithms
- **[AutoTune Algorithm](./autotune-algorithm.md)** - Lambda delay compensation, transient and fuel-cut filtering, hit weighting, and recommendation calculation
- **[Table Operations](./table-operations.md)** - Interpolation, smoothing, scaling, and re-binning algorithms

### Data Formats
- **[INI File Format](./ini-format.md)** - The sections of an ECU definition file
- **[INI Parser](./ini-parser.md)** - ECU definition file parsing, expression evaluation, and validation

### Communication
- **[ECU Protocol](./ecu-protocol.md)** - Binary and text-based communication protocols, command structure, and error handling

### Core Systems
- **[Version Control](./version-control.md)** - Git integration, tune fingerprinting, and migration detection
- **[Lua Scripting](./lua-scripting.md)** - Sandboxed runtime, API reference, and security model
- **[Plugin System](./plugin-system.md)** - WASM plugin host, permissions, and sandboxing
- **[Port Editor](./port-editor.md)** - Pin assignment UI and conflict detection rules
- **[Action Scripting](./action-scripting.md)** - The actions a script or the AI assistant can make
- **[AI Assistant](./ai-assistant.md)** - Bring-your-own-LLM agent loop, provider trait, validation extensions

## Philosophy

LibreTune's technical implementation follows these principles:

1. **Type Safety** - Extensive use of Rust's type system to prevent errors at compile time
2. **Error Handling** - All operations return `Result<T, E>` for explicit error handling
3. **Performance** - Zero-copy parsing, efficient memory usage, and async I/O
4. **Compatibility** - Support for multiple ECU platforms while maintaining clean abstractions
5. **Testability** - Unit tests for all critical algorithms and data structures

## Source Code Organization

```
crates/
├── libretune-core/          # Pure Rust library (no UI dependencies)
│   ├── src/
│   │   ├── autotune/         # AutoTune algorithms (incl. delay_measure.rs,
│   │   │                    # the AFR transport-delay step test)
│   │   ├── ini/              # INI parser and data structures
│   │   ├── protocol/         # ECU communication protocols
│   │   ├── table_ops.rs      # Table manipulation algorithms
│   │   ├── table_file.rs     # TunerStudio .table single-table IO
│   │   ├── pin_conflict.rs   # Pin conflict scan & gating rules
│   │   ├── dash/             # Dashboard format parser/writer
│   │   ├── project/          # Project and version control
│   │   └── lua/              # Lua scripting runtime
│   └── tests/                # Unit and integration tests
├── libretune-backend/       # App state and operations, no UI toolkit
│   └── src/                 # One module per topic (connection, tables,
│                            # AutoTune, logging, …), tested without a UI
└── libretune-gpui/          # The desktop app (GPUI)
    ├── src/                 # One module per tab, dialog and panel
    │   ├── ui/              # The app's own components (see ui/mod.rs)
    │   └── workspace/       # The main window: panes, menus, pop-outs
    ├── locales/             # Translations, one folder per language
    └── app-icon/            # The icon in every size
```

## Performance Characteristics

| Operation | Complexity | Notes |
|-----------|-----------|-------|
| INI parsing | O(n) | Single-pass parser with minimal allocations |
| Table interpolation | O(1) | Bilinear interpolation for 2D tables |
| AutoTune recommendation | O(k) | k = number of data points in buffer |
| Dashboard rendering | O(g) | g = number of gauges, 60 FPS target |
| Git commit | O(n) | n = number of changed pages |

## Thread Safety

LibreTune uses Rust's ownership system and tokio async runtime for safe concurrent operations:

- **ECU Communication** - Single connection per project, guarded by `Arc<Mutex<Connection>>`
- **Realtime Streaming** - Background tokio task emits events to the UI
- **AutoTune State** - Mutex-protected state in `libretune_backend::Backend`
- **Settings** - Atomic file writes with temporary files and rename

## See Also

- [CONTRIBUTING.md](../../CONTRIBUTING.md) - Developer setup and contribution guidelines
- [Supported ECUs](../src/reference/supported-ecus.md) - The user manual's page
- [Design system and migration notes](../gpui/PLAN.md) - How the GPUI app was built
