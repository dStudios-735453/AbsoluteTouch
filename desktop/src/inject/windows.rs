//! Windows input injection.
//!
//! The backend drives the system cursor with `SendInput`, using absolute
//! coordinates over the whole virtual desktop. That is the path games read:
//! raw input and `WM_MOUSEMOVE` both see a real cursor, so osu! needs no
//! special device, and a multi-monitor or unusual layout needs no metrics
//! query because `MOUSEEVENTF_VIRTUALDESK` normalizes to the virtual screen.
//!
//! Coordinates are already mapped to `0..=65535` by [`crate::mapping`], which
//! is also the range `SendInput` expects, so one sample becomes one
//! `SendInput` call: a move plus any button change. Batching matters for more
//! than latency: a click must land at the new position, so the move is
//! inserted first and the button second inside the same call.
//!
//! The state machine that decides which events a sample produces is plain
//! data and is compiled on every platform, so its tests run on Linux. Only the
//! `SendInput` call is Windows-specific.

#![cfg_attr(
    target_os = "windows",
    expect(
        unsafe_code,
        reason = "Win32 input injection has no safe wrapper that covers the whole input contract"
    )
)]

#[cfg(target_os = "windows")]
use crate::inject::{DeviceMode, InjectError, Injector};
use crate::mapping::MappedSample;

/// One input event, independent of the Win32 structures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// Move the cursor to a normalized virtual-desktop position.
    Move {
        /// Horizontal position, `0..=65535`.
        x: u16,
        /// Vertical position, `0..=65535`.
        y: u16,
    },
    /// Press or release the primary button.
    Left {
        /// `true` to press, `false` to release.
        pressed: bool,
    },
    /// Press or release the secondary button.
    Right {
        /// `true` to press, `false` to release.
        pressed: bool,
    },
}

/// Buttons and contact carried from one sample to the next.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    /// The primary button is down.
    contact: bool,
    /// The secondary button is down.
    barrel: bool,
}

impl State {
    /// Build the events for one sample.
    ///
    /// The move comes first so a press in the same sample lands at the new
    /// position, and a hovering sample therefore only moves.
    fn sample_events(&mut self, sample: &MappedSample) -> Vec<Event> {
        let mut events = Vec::with_capacity(3);
        events.push(Event::Move {
            x: sample.x,
            y: sample.y,
        });

        if self.contact != sample.contact {
            events.push(Event::Left {
                pressed: sample.contact,
            });
            self.contact = sample.contact;
        }

        let barrel = sample.barrel && !sample.finger;
        if self.barrel != barrel {
            events.push(Event::Right { pressed: barrel });
            self.barrel = barrel;
        }

        events
    }

    /// Build a full release, independent of the tracked state.
    ///
    /// Both buttons are released unconditionally: an unmatched release is
    /// harmless, a stuck button is not. The secondary button is released
    /// first so the primary button and its drag end last.
    fn release_events(&mut self) -> Vec<Event> {
        *self = Self::default();
        vec![
            Event::Right { pressed: false },
            Event::Left { pressed: false },
        ]
    }
}

/// Windows pointer injector.
#[cfg(target_os = "windows")]
#[derive(Debug)]
pub struct WindowsInjector {
    state: State,
}

#[cfg(target_os = "windows")]
impl WindowsInjector {
    /// Create a backend for the requested device shape.
    ///
    /// # Errors
    ///
    /// Returns [`InjectError::Unavailable`] for pen mode, which needs the
    /// synthetic pen API and is not implemented yet.
    pub fn new(mode: DeviceMode) -> Result<Self, InjectError> {
        match mode {
            DeviceMode::Pointer => Ok(Self {
                state: State::default(),
            }),
            DeviceMode::Tablet => Err(InjectError::Unavailable(
                "the Windows backend injects a pointer; pen mode (device = \"tablet\") is not \
                 implemented yet"
                    .to_owned(),
            )),
        }
    }
}

#[cfg(target_os = "windows")]
impl Injector for WindowsInjector {
    fn inject(&mut self, sample: &MappedSample) -> Result<(), InjectError> {
        let events = self.state.sample_events(sample);
        win32::send(&events)
    }

    fn release_all(&mut self) -> Result<(), InjectError> {
        let events = self.state.release_events();
        win32::send(&events)
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::mem::size_of;

    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
        MOUSEINPUT, SendInput,
    };

    use super::Event;
    use crate::inject::InjectError;

    /// Insert every event in one `SendInput` call.
    ///
    /// A zero count means the desktop rejected the input, which happens when
    /// the process runs below the desktop's integrity level or another thread
    /// holds the input desktop. The error carries the count so the log says
    /// whether the batch was rejected whole or in part.
    pub(super) fn send(events: &[Event]) -> Result<(), InjectError> {
        let inputs: Vec<INPUT> = events.iter().copied().map(to_input).collect();
        let count = u32::try_from(inputs.len())
            .map_err(|_| InjectError::Failed("too many events in one batch".to_owned()))?;

        // SAFETY: `inputs` is a live slice of `count` initialized `INPUT`
        // values, and `cbSize` is the size of the struct the array contains,
        // which is the contract `SendInput` documents.
        let sent = unsafe {
            SendInput(
                count,
                inputs.as_ptr(),
                i32::try_from(size_of::<INPUT>()).unwrap_or(0),
            )
        };

        if sent == count {
            return Ok(());
        }

        // SAFETY: `GetLastError` reads the calling thread's last-error value
        // and has no preconditions.
        let code = unsafe { GetLastError() };
        Err(InjectError::Failed(format!(
            "SendInput inserted {sent} of {count} events (Win32 error {code})"
        )))
    }

    /// Translate one event into the `INPUT` structure `SendInput` expects.
    fn to_input(event: Event) -> INPUT {
        match event {
            Event::Move { x, y } => mouse_input(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                i32::from(x),
                i32::from(y),
            ),
            Event::Left { pressed } => mouse_input(
                if pressed {
                    MOUSEEVENTF_LEFTDOWN
                } else {
                    MOUSEEVENTF_LEFTUP
                },
                0,
                0,
            ),
            Event::Right { pressed } => mouse_input(
                if pressed {
                    MOUSEEVENTF_RIGHTDOWN
                } else {
                    MOUSEEVENTF_RIGHTUP
                },
                0,
                0,
            ),
        }
    }

    /// Build a mouse `INPUT` with no timestamp or extra info.
    fn mouse_input(flags: u32, dx: i32, dy: i32) -> INPUT {
        // SAFETY: an all-zero `INPUT` is valid: the tag selects the mouse
        // union member, which `mouse_input` then writes in full. `INPUT` has
        // no references or other invariants that zeroing could break.
        let mut input: INPUT = unsafe { std::mem::zeroed() };
        input.r#type = INPUT_MOUSE;
        input.Anonymous.mi = MOUSEINPUT {
            dx,
            dy,
            mouseData: 0,
            dwFlags: flags,
            time: 0,
            dwExtraInfo: 0,
        };
        input
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, State};
    use crate::mapping::{MappedSample, Tilt};

    fn sample() -> MappedSample {
        MappedSample {
            x: 1_000,
            y: 2_000,
            pressure: 30_000,
            tilt: Some(Tilt { x: 12, y: -34 }),
            twist: 0,
            contact: true,
            hover: false,
            eraser: false,
            barrel: false,
            finger: false,
        }
    }

    fn move_event(x: u16, y: u16) -> Event {
        Event::Move { x, y }
    }

    #[test]
    fn a_contact_moves_then_presses() {
        let mut state = State::default();
        let events = state.sample_events(&sample());

        assert_eq!(
            events,
            vec![move_event(1_000, 2_000), Event::Left { pressed: true }]
        );
        assert!(state.contact);
    }

    #[test]
    fn a_hovering_sample_only_moves() {
        let mut state = State::default();
        let mut hover = sample();
        hover.contact = false;
        hover.hover = true;

        assert_eq!(state.sample_events(&hover), vec![move_event(1_000, 2_000)]);
        assert!(!state.contact);
    }

    #[test]
    fn a_held_stroke_does_not_repeat_the_button() {
        let mut state = State::default();
        state.sample_events(&sample());

        let mut next = sample();
        next.x = 4_000;
        assert_eq!(state.sample_events(&next), vec![move_event(4_000, 2_000)]);
    }

    #[test]
    fn releasing_the_tip_sends_one_button_up() {
        let mut state = State::default();
        state.sample_events(&sample());

        let mut lifted = sample();
        lifted.contact = false;
        lifted.hover = true;
        assert_eq!(
            state.sample_events(&lifted),
            vec![move_event(1_000, 2_000), Event::Left { pressed: false }]
        );
        assert!(!state.contact);
    }

    #[test]
    fn the_barrel_is_the_secondary_button() {
        let mut state = State::default();
        let mut barrel = sample();
        barrel.barrel = true;

        assert_eq!(
            state.sample_events(&barrel),
            vec![
                move_event(1_000, 2_000),
                Event::Left { pressed: true },
                Event::Right { pressed: true },
            ]
        );
        assert!(state.barrel);

        assert_eq!(state.sample_events(&barrel), vec![move_event(1_000, 2_000)]);
    }

    #[test]
    fn a_finger_cannot_press_the_barrel() {
        let mut state = State::default();
        let mut finger = sample();
        finger.finger = true;
        finger.barrel = true;

        let events = state.sample_events(&finger);

        assert_eq!(
            events,
            vec![move_event(1_000, 2_000), Event::Left { pressed: true }]
        );
        assert!(!state.barrel);
    }

    #[test]
    fn release_sends_both_buttons_up_and_forgets_the_state() {
        let mut state = State::default();
        state.sample_events(&sample());

        let events = state.release_events();

        assert_eq!(
            events,
            vec![
                Event::Right { pressed: false },
                Event::Left { pressed: false },
            ]
        );
        assert!(!state.contact);
        assert!(!state.barrel);
    }

    #[test]
    fn release_is_idempotent() {
        let mut state = State::default();
        assert_eq!(state.release_events(), state.release_events());
    }

    #[test]
    fn the_cursor_follows_the_samples_exactly() {
        let mut state = State::default();
        let mut corner = sample();
        corner.x = u16::MAX;
        corner.y = 0;

        assert_eq!(
            state.sample_events(&corner),
            vec![move_event(u16::MAX, 0), Event::Left { pressed: true }]
        );
    }
}
