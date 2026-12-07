# Hyprtablet

Native GTK/libadwaita utility for mapping graphics tablets to monitors on Hyprland.

Hyprtablet detects monitors and tablet devices through `hyprctl`, then applies the selected monitor with Hyprland's native tablet configuration:

```sh
hyprctl keyword input:tablet:output <monitor-name>
```

## Features

- Detects whether the current session is Hyprland.
- Lists connected monitors from `hyprctl monitors -j`.
- Lists detected tablets from `hyprctl devices -j`.
- Applies tablet mapping to a selected monitor.
- Supports a full-desktop mapping option by clearing `input:tablet:output`.
- Uses native GTK4/libadwaita UI.

## Requirements

- Arch Linux or an Arch-based distribution
- Hyprland
- `hyprctl`
- GTK4 and libadwaita

Install runtime dependencies on Arch:

```sh
sudo pacman -S gtk4 libadwaita
```

To build from source you also need the Rust toolchain (`cargo`).

## Run From Source

```sh
cargo run --release
```

## Test

```sh
cargo test
```

Tests use a fake `hyprctl` runner and never touch your live session.

## Package From A Release Tag

```sh
makepkg -si
```

The included `PKGBUILD` expects a GitHub release tag matching `v0.2.0`. A `hyprtablet-git` PKGBUILD lives in `packaging/aur/hyprtablet-git/`.

## Current Scope

Hyprland exposes `input:tablet:output` as a global tablet setting. This means the current MVP maps all tablet tools together. Per-tablet mapping can be added later if Hyprland exposes stable per-device tablet options.
