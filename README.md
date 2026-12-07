# Hyprtablet

Native GTK/libadwaita utility for mapping graphics tablets to monitors on Hyprland.

Hyprtablet detects monitors and tablet devices through `hyprctl`, then applies the selected monitor with Hyprland's native tablet configuration:

```sh
hyprctl keyword input:tablet:output <monitor-name>
```

## Features

- Detects whether the current session is Hyprland.
- Draws the connected monitors (from `hyprctl monitors -j`) as a layout canvas at their real position, size, scale and rotation. Click monitors to select them; a list of check rows below mirrors the selection for keyboard and screen-reader use.
- Lists detected tablets from `hyprctl devices -j`.
- Applies tablet mapping to one selected monitor with `input:tablet:output`.
- Maps the tablet across several selected monitors by clearing `input:tablet:output` and setting `input:tablet:region_position` / `input:tablet:region_size` to the bounding box of the selection.
- Supports a full-desktop mapping option by clearing the output and resetting the region to `0 0`.
- Marks the monitor(s) the tablet is currently mapped to, including region mappings that match a set of monitors.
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

Hyprland exposes `input:tablet:output` and the region options as global tablet settings. This means all tablet tools are mapped together. A multi-monitor selection maps the tablet to the bounding box of the selected monitors, so gaps between non-adjacent monitors are part of the mapped area. Per-tablet mapping can be added later if Hyprland exposes stable per-device tablet options.
