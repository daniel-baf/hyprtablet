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
- Supports a full-desktop mapping option by clearing the output and resetting the region to `0 0`. Lua configs (`hyprland.lua`) refuse `0 0`, so there the region is set to cover every monitor, which maps the same area.
- Marks the monitor(s) the tablet is currently mapped to, including region mappings that match a set of monitors.
- Binds the tablet's four ExpressKeys to keyboard shortcuts through OpenTabletDriver, with Drawing, Desktop and Clear presets. See [ExpressKeys](#expresskeys).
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

Optional: [OpenTabletDriver](https://opentabletdriver.net) (`opentabletdriver` in the AUR) for ExpressKey shortcuts.

## Run From Source

```sh
cargo run --release
```

## Test

```sh
cargo test
```

Tests use fake `hyprctl` and `otd` runners and never touch your live session or your OpenTabletDriver settings.

## Package From A Release Tag

```sh
makepkg -si
```

The included `PKGBUILD` expects a GitHub release tag matching `v0.2.0`. A `hyprtablet-git` PKGBUILD lives in `packaging/aur/hyprtablet-git/`.

## ExpressKeys

Hyprland cannot rebind tablet buttons, so Hyprtablet uses OpenTabletDriver's `otd` console for them:

1. Install OpenTabletDriver and start its daemon (`systemctl --user enable --now opentabletdriver`). Follow its docs to stop the kernel `wacom` driver from claiming the tablet.
2. Connect the tablet by USB. Hyprtablet shows "OpenTabletDriver ready" when exactly one tablet is detected.
3. Type one shortcut per ExpressKey, or start from a preset. Use `+` between keys (`Control+Z`, `Control+Shift+Z`, `Super+1`); `ctrl`, `cmd`, `meta` and `win` are accepted as aliases. An empty field disables the button.
4. Press **Save & Apply ExpressKeys**.

Hyprtablet exports the current OpenTabletDriver settings, changes only the first four auxiliary bindings of that tablet's profile, loads them and saves them as the daemon's defaults. Pen buttons, other profiles and other settings are kept. The shortcuts are also stored in `$XDG_CONFIG_HOME/hyprtablet/settings.json` (`~/.config/hyprtablet/settings.json`) so the fields are filled on the next start.

## Current Scope

Hyprland exposes `input:tablet:output` and the region options as global tablet settings. This means all tablet tools are mapped together. A multi-monitor selection maps the tablet to the bounding box of the selected monitors, so gaps between non-adjacent monitors are part of the mapped area. Per-tablet mapping can be added later if Hyprland exposes stable per-device tablet options.
