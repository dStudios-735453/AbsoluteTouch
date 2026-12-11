# 0013: Windows injection through `SendInput`

- **Status:** Accepted
- **Date:** 2026-10-30

## Context

osu! players are mostly on Windows, so Windows is the first backend after the
Linux reference. The protocol and mapping already deliver normalized `0..=65535`
coordinates inside the configured target, which is exactly the range
`SendInput` accepts for absolute mouse events.

Two Win32 routes exist:

- `SendInput` mouse events: a real system cursor, visible to every application,
  games included. No pressure or tilt.
- Synthetic pen (`CreateSyntheticPointerDevice` plus `InjectSyntheticPointerInput`):
  pen events with pressure, tilt, and eraser flags, but it needs pixel
  coordinates over the virtual desktop, DPI awareness, and a device handle with
  a matching lifetime.

The crate denies `unsafe`, and both routes are raw FFI with no safe wrapper that
covers the whole contract.

## Decision

- Ship the `SendInput` pointer backend first: one `SendInput` call per sample
  with `MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`, so
  the full virtual desktop is addressable without querying monitor metrics, and
  multi-monitor layouts work unchanged.
- Insert the move before the button change in the same call, so a click lands at
  the new position.
- Release both buttons unconditionally on `release_all`. An unmatched release is
  harmless; a stuck button is not.
- Reject `device = "tablet"` with an explicit message until synthetic pen
  support lands. Silent fallback to the pointer would hide that pressure and
  tilt are not being delivered.
- Keep the mapping logic in a platform-independent state machine and test it on
  Linux under `cfg(test)`; only the `SendInput` call is Windows-only.
- Allow `unsafe` in this module alone with a scoped expectation, and lower the
  crate lint from `forbid` to `deny` so the rest of the crate stays unsafe-free.
- Keep the backend beta until the Windows checklist in `docs/testing.md` passes
  on real hardware.

## Consequences

- Games see ordinary absolute mouse input, which is what osu! reads; there is no
  tablet-class device to select.
- Pressure, tilt, hover age, and eraser semantics are lost on Windows for now.
- A process that runs below the desktop's integrity level cannot inject input;
  the error reports how many events `SendInput` accepted so the log distinguishes
  a rejected batch from a partial one.
- The Windows CI jobs compile, lint, and unit-test the backend, but no CI job can
  prove a real cursor moved. Only the manual checklist can.
