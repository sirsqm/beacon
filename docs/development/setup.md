# Development setup

## Toolchain

Beacon uses stable Rust, edition 2024, with a minimum supported Rust version of
1.95 (driven by the current `eframe` release).

```bash
rustup show
rustup component add rustfmt clippy
```

The repository pins the channel in `rust-toolchain.toml`.

## FFmpeg

Beacon uses an FFmpeg sidecar for media import, probing, thumbnails, waveforms,
preview decode, and export encoding. FFmpeg is a runtime dependency; the build
itself does not need FFmpeg headers or libraries.

- `ffmpeg` and `ffprobe` must be on `PATH`, or
- set `BEACON_FFMPEG` and `BEACON_FFPROBE` to explicit binary paths.

Media integration tests generate short fixtures with FFmpeg and skip with an
explanatory message when the binaries are unavailable. See
[ADR 0008](../adr/0008-media-backend.md).

## Windows

Windows is the primary development and release target.

1. Install [rustup](https://rustup.rs/) with the `x86_64-pc-windows-msvc`
   toolchain.
2. Install Visual Studio Build Tools with the **Desktop development with C++**
   workload (MSVC linker and Windows SDK).
3. Verify:

```powershell
rustc --version
cargo --version
```

4. Install FFmpeg and make sure `ffmpeg` and `ffprobe` are on `PATH`:

```powershell
winget install --id Gyan.FFmpeg
```

or, with Chocolatey:

```powershell
choco install ffmpeg -y
```

No additional system libraries are required for the default `wgpu` backend.
Audio output uses the system default WASAPI device through `cpal`.

## Linux

The UI uses `wgpu` through `eframe`. Debian/Ubuntu development packages:

```bash
sudo apt-get update
sudo apt-get install -y \
  pkg-config \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libx11-dev libxcb1-dev \
  libxcursor-dev libxi-dev libxrandr-dev \
  libgl1-mesa-dev libegl1-mesa-dev \
  libasound2-dev libudev-dev libfontconfig1-dev \
  ffmpeg
```

`libasound2-dev` is required for audio output through `cpal`. Fedora equivalents
include `libxkbcommon-devel`, `wayland-devel`, `libX11-devel`, `libXcursor-devel`,
`libXi-devel`, `libXrandr-devel`, `mesa-libGL-devel`, `alsa-lib-devel`,
`systemd-devel`, and `fontconfig-devel`, plus `ffmpeg-free` or `ffmpeg` from RPM
Fusion.

## Build and run

```bash
cargo build --workspace
cargo run -p beacon-app
```

Release build:

```bash
cargo build --release -p beacon-app
```

The binary is `target/release/beacon` on Linux and
`target\release\beacon.exe` on Windows.

## MCP server

Build the headless automation server:

```bash
cargo build -p beacon-mcp
```

Run it with a project file:

```bash
cargo run -p beacon-mcp -- path/to/project.json
```

or set `BEACON_PROJECT`. See [MCP server](../architecture/mcp-server.md) for
client configuration and the protocol surface.

## Quality commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo doc --workspace --no-deps
```

Aliases:

```bash
cargo fmt-check
cargo lint
cargo test-all
cargo doc-check
```

## Logging

The application initializes `tracing` and respects `RUST_LOG`:

```bash
RUST_LOG=debug cargo run -p beacon-app
```

```powershell
$env:RUST_LOG = "debug"; cargo run -p beacon-app
```

## Troubleshooting

### `wgpu` or surface creation fails on Linux

- Confirm the X11 or Wayland development packages are installed.
- Try `WINIT_UNIX_BACKEND=x11 cargo run -p beacon-app` or the Wayland equivalent
  to isolate a compositor issue.
- In headless CI, compile and test only; do not launch the window.

### Linker not found on Windows

Install the MSVC build tools and reopen the terminal so the environment is
refreshed.

### No audio output

- Confirm an output device exists and is not muted.
- On Linux, verify `libasound2-dev` was present at build time and that the user
  can access the default ALSA or PipeWire device.
- Preview playback continues without audio and reports the mixer or device error
  in the status bar.

### Export fails immediately

- Confirm `ffmpeg` is on `PATH` or `BEACON_FFMPEG` points to a working binary.
- Check the status bar; FFmpeg's stderr is returned in the export error.
- The current default preset is H.264/AAC MP4. Other codec/container settings
  are modelled but not yet covered by regression fixtures.

### Slow first build

`wgpu` and its dependencies are substantial. The first build dominates; later
builds use Cargo's incremental cache. CI uses `Swatinem/rust-cache`.
