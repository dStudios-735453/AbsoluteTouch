# Linux packaging

These manifests build the same `desktop/` crate for four Linux package systems.
They are starting points, not CI-validated releases: the Arch package has been
built locally, while the Flatpak, Snap, and Void manifests have only been
parsed. Test each one on its target system before publishing.

| Directory  | Output                       | Build with                                                                                                          |
| ---------- | ---------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `arch/`    | `absolutetouch` package      | `cd pkg_mgrs/linux/arch && makepkg -si`                                                                             |
| `flatpak/` | `org.dstudios.absolutetouch` | `cd pkg_mgrs/linux/flatpak && flatpak-builder --user --install --force-clean build org.dstudios.absolutetouch.yaml` |
| `snap/`    | classic `absolutetouch` snap | `cd pkg_mgrs/linux/snap && snapcraft`                                                                               |
| `void/`    | xbps-src template            | copy into `void-packages/srcpkgs/absolutetouch` and run `./xbps-src pkg absolutetouch`                              |

## Pinned source

There is no upstream `v0.0.1` tag yet. Every manifest pins the public `main`
commit `50a5f5fe17a80d9311d75e2260a0fe9ca5ea2e88` and reports version `0.0.1`.
When a tag exists, replace `_commit`/`source-commit` with the tag, update
`version`/`pkgver`, and refresh the Arch and Void checksums. The Arch manifest
needs `sha256sums` for the source tarball and the two helper files; the Void
manifest needs the tarball checksum.

## Host requirements

All four packages expect the desktop side of the setup in
[`docs/setup.md`](../../docs/setup.md):

- `/dev/uinput` loaded and writable by the active session, normally through the
  shipped udev rule and `uinput` modules-load entry.
- `usbmuxd` running for USB sessions. Wi-Fi sessions do not need it.
- Port `37689/udp` reachable for Wi-Fi and `37690/tcp` for USB.

Arch and Void ship `70-absolutetouch.rules` in `/usr/lib/udev/rules.d` and
`uinput.conf` in `/usr/lib/modules-load.d`. Flatpak and Snap cannot install
host udev rules from an app package, so set those up manually, then
`sudo modprobe uinput`.

Flatpak grants `--device=all` for `/dev/uinput`, `--share=network` for Wi-Fi,
and `--filesystem=/run/usbmuxd` for USB. `--device=all` is broader than this
app needs; narrow it only after verifying that `/dev/uinput` still works. The
manifest also allows network in the build sandbox so cargo can fetch crates.
A Flathub submission must replace that with a generated `cargo-sources.json`
and an offline build. The rust-stable SDK extension currently ships Rust 1.98,
so the manifest passes `--ignore-rust-version` for the crate's declared 1.99;
drop that flag when the extension catches up.

Snap uses classic confinement because strict confinement has no interface for
`/dev/uinput` or the host `usbmuxd` socket. Installing with `--classic` is
required:

```sh
sudo snap install --classic --dangerous absolutetouch_0.0.1_amd64.snap
```

## Checks

Before proposing a package, build it, run `absolutetouch doctor`, and run a
short Wi-Fi or USB session. Use `--dry-run` when only the session path needs
testing.
