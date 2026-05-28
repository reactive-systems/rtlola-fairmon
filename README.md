<img src="./fairmon_logo.png" width="400">

---

FairMon is a graphical interface for fairness monitoring with [RTLola](https://rtlola.org).
It provides an intuitive configuration interface for the monitor and enables visualization of its results at runtime.

![Screenshot of the FairMon frontend](./fairmon_screenshot.png)

<!-- It is built on the following repositories:

- https://github.com/reactive-systems/rtlola-streamir
- https://github.com/reactive-systems/RTLola-Frontend
- https://github.com/reactive-systems/RTLola-Interpreter -->

## Running FairMon

We provide [prebuild binaries](https://github.com/reactive-systems/rtlola-fairmon/releases) for running FairMon.
We recommend downloading and running the `fairmon_*.AppImage` image:
```bash
chmod +x fairmon_*.AppImage
./fairmon_*.AppImage
```

## Building from Source

FairMon is implemented using Rust and Tauri. It requires an installation of Rust and pnpm.

To run the graphical interface of FairMon, execute
```
pnpm tauri dev
```
inside the `gui` subdirectory.

Further, a command line interface is available as
```
cargo run --bin rtlola-dsa
```

## EU API

To access the EU Transparency API, an API key is required.
We refer to the [EU research API](https://transparency.dsa.ec.europa.eu/page/research-api) for more information.

## Specifications

Sample specifications to run with the EU API can be found in the `specs` subdirectory.
