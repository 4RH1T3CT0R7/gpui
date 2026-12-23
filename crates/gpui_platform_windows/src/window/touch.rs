//! Touchscreens. Each finger is followed from `WM_POINTERDOWN` until it is lifted or cancelled and
//! goes to GPUI as raw touches, which it turns into taps, pans and long presses. Handling these
//! messages also keeps Windows from turning the finger into a mouse.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use gpui::{GestureTuning, Pixels, PlatformInput, Point, TouchEvent, TouchId, TouchPhase};
use gpui_util::ResultExt;
use smallvec::{SmallVec, smallvec};
use windows::Win32::{
    Foundation::WPARAM,
    System::Performance::QueryPerformanceCounter,
    UI::{Input::Pointer::*, WindowsAndMessaging::*},
};

use super::WindowsWindowInner;
use crate::{util::HiLoWord, vsync::QPC_TICKS_PER_SECOND, vsync_cadence::duration_from_qpc};

/// The fingers on a window.
#[derive(Default)]
pub(super) struct Touches {
    down: RefCell<SmallVec<[Touch; 2]>>,
    /// Windows gives the id of a lifted finger to a later one. A `TouchId` is never reused.
    last_id: Cell<u64>,
    /// Ends of touches that GPUI still has to hear about.
    cancelled: RefCell<Vec<TouchEvent>>,
}

struct Touch {
    /// The id Windows uses for the finger until it is lifted.
    pointer: u32,
    id: TouchId,
    start: Point<Pixels>,
    position: Point<Pixels>,
    release: Release,
}

/// What lifting the finger now would do, as far as the window can tell. A claimed long press and
/// a finger that stops a fling also count as a tap here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Release {
    Tap,
    /// The finger moved, or it is down next to another one: GPUI recognizes one at a time.
    NoTap,
    /// GPUI no longer follows the finger, but Windows still reports it.
    Ignored,
}

/// One reading of a finger.
struct Sample {
    position: Point<Pixels>,
    force: Option<f32>,
    time: Instant,
}

impl Touch {
    fn event(&mut self, phase: TouchPhase, sample: Sample) -> TouchEvent {
        self.position = sample.position;
        let slop = f64::from(GestureTuning::default().touch_slop);
        if self.release == Release::Tap && (self.position - self.start).magnitude() > slop {
            self.release = Release::NoTap;
        }
        TouchEvent {
            id: self.id,
            phase,
            position: sample.position,
            predicted_position: None,
            force: sample.force,
            timestamp: Some(sample.time),
        }
    }

    fn cancel(&mut self) -> Option<TouchEvent> {
        if self.release == Release::Ignored {
            return None;
        }
        self.release = Release::Ignored;
        let sample = Sample {
            position: self.position,
            force: None,
            time: Instant::now(),
        };
        Some(self.event(TouchPhase::Cancelled, sample))
    }
}

impl Touches {
    fn is_down(&self, pointer: u32) -> bool {
        self.down
            .borrow()
            .iter()
            .any(|touch| touch.pointer == pointer)
    }

    fn start(&self, pointer: u32, sample: Sample) -> TouchEvent {
        let mut down = self.down.borrow_mut();
        let is_only = down.iter().all(|touch| touch.release == Release::Ignored);
        self.last_id.set(self.last_id.get() + 1);
        let mut touch = Touch {
            pointer,
            id: TouchId(self.last_id.get()),
            start: sample.position,
            position: sample.position,
            release: if is_only {
                Release::Tap
            } else {
                Release::NoTap
            },
        };
        let event = touch.event(TouchPhase::Started, sample);
        down.push(touch);
        event
    }

    fn lift(&self, pointer: u32) -> Option<Touch> {
        let mut down = self.down.borrow_mut();
        let index = down.iter().position(|touch| touch.pointer == pointer)?;
        Some(down.remove(index))
    }
}

impl WindowsWindowInner {
    pub(super) fn handle_pointer_msg(self: &Rc<Self>, msg: u32, wparam: WPARAM) -> Option<isize> {
        let pointer = u32::from(wparam.loword());
        let is_ours = match msg {
            WM_POINTERDOWN => is_touch(pointer),
            _ => self.state.touches.is_down(pointer),
        };
        if !is_ours {
            return None;
        }
        let is_cancelled = u32::from(wparam.hiword()) & POINTER_MESSAGE_FLAG_CANCELED != 0;
        let phase = match msg {
            WM_POINTERDOWN if !is_cancelled => TouchPhase::Started,
            WM_POINTERUPDATE if !is_cancelled => TouchPhase::Moved,
            WM_POINTERUP if !is_cancelled => TouchPhase::Ended,
            _ => TouchPhase::Cancelled,
        };
        self.handle_touch(pointer, phase, &touch_history(pointer));
        Some(0)
    }

    /// `history` is what Windows knows of the finger since its last message, the newest first.
    pub(super) fn handle_touch(
        self: &Rc<Self>,
        pointer: u32,
        phase: TouchPhase,
        history: &[POINTER_TOUCH_INFO],
    ) {
        let touches = &self.state.touches;
        let clock = SampleClock::now();
        let sample = |info: &POINTER_TOUCH_INFO| Sample {
            // `ptPixelLocation` is where Windows expects the finger to be soon.
            position: self.client_position(info.pointerInfo.ptPixelLocationRaw),
            force: (info.touchMask & TOUCH_MASK_PRESSURE != 0)
                .then(|| (info.pressure as f32 / 1024.).min(1.)),
            time: clock.instant(info.pointerInfo.PerformanceCount),
        };
        let events: SmallVec<[TouchEvent; 1]> = match (phase, history) {
            (TouchPhase::Started, [newest, ..]) => {
                // Windows gave the id out again, so the end of the last finger got lost.
                self.cancel_touch(pointer);
                smallvec![touches.start(pointer, sample(newest))]
            }
            (TouchPhase::Moved, _) => {
                let mut down = touches.down.borrow_mut();
                let Some(touch) = down
                    .iter_mut()
                    .find(|touch| touch.pointer == pointer && touch.release != Release::Ignored)
                else {
                    return;
                };
                let samples = history.iter().rev().map(sample);
                samples.map(|sample| touch.event(phase, sample)).collect()
            }
            (TouchPhase::Ended, [newest, ..]) => {
                let Some(mut touch) = touches.lift(pointer) else {
                    return;
                };
                let event = touch.event(phase, sample(newest));
                match touch.release {
                    Release::Tap => self.end_ime_composition(),
                    Release::NoTap => {}
                    Release::Ignored => return,
                }
                smallvec![event]
            }
            (TouchPhase::Cancelled, _) | (TouchPhase::Started | TouchPhase::Ended, []) => {
                self.cancel_touch(pointer);
                return;
            }
        };
        self.dispatch_touches(events);
    }

    fn cancel_touch(self: &Rc<Self>, pointer: u32) {
        let touch = self.state.touches.lift(pointer);
        self.report_cancelled(touch.and_then(|mut touch| touch.cancel()));
    }

    /// Cancels the touches of all fingers, but keeps the fingers until they are lifted. Windows
    /// still reports them, and must not take one for a mouse halfway.
    pub(super) fn cancel_touches(self: &Rc<Self>) {
        let mut down = self.state.touches.down.borrow_mut();
        self.report_cancelled(down.iter_mut().filter_map(Touch::cancel));
    }

    fn report_cancelled(self: &Rc<Self>, events: impl IntoIterator<Item = TouchEvent>) {
        let mut cancelled = self.state.touches.cancelled.borrow_mut();
        cancelled.extend(events);
        if cancelled.is_empty() {
            return;
        }
        // Opening a dialog disables this window while GPUI is updating, so GPUI is told later.
        let this = self.clone();
        self.resources
            .executor
            .spawn(async move { this.dispatch_touches(SmallVec::new()) })
            .detach();
    }

    fn dispatch_touches(&self, events: SmallVec<[TouchEvent; 1]>) {
        let mut func = self.state.callbacks.input.take();
        // The recognizer ignores a new finger while it waits for the end of another one.
        let cancelled = self.state.touches.cancelled.take();
        for event in cancelled.into_iter().chain(events) {
            let is_end = match event.phase {
                TouchPhase::Started | TouchPhase::Moved => false,
                TouchPhase::Ended | TouchPhase::Cancelled => true,
            };
            let result = func
                .as_mut()
                .map(|func| func(PlatformInput::Touch(event.clone())));
            // An event that arrives while GPUI is updating gets lost, and doesn't propagate. So
            // the end goes out again before the next touch. If a listener stopped it instead,
            // GPUI ignores the second one.
            if is_end && !result.is_some_and(|result| result.propagate) {
                self.state.touches.cancelled.borrow_mut().push(TouchEvent {
                    phase: TouchPhase::Cancelled,
                    ..event
                });
            }
        }
        self.state.callbacks.input.set(func);
    }
}

fn is_touch(pointer: u32) -> bool {
    let mut kind = POINTER_INPUT_TYPE::default();
    // SAFETY: `kind` is writable.
    unsafe { GetPointerType(pointer, &mut kind) }.is_ok() && kind == PT_TOUCH
}

/// Reads the samples that Windows merged into the current message, the newest first.
fn touch_history(pointer: u32) -> Vec<POINTER_TOUCH_INFO> {
    let mut count = 0;
    // SAFETY: Without a buffer, this only counts the samples.
    if unsafe { GetPointerTouchInfoHistory(pointer, &mut count, None) }.is_err() {
        return Vec::new();
    }
    let mut history = vec![POINTER_TOUCH_INFO::default(); count as usize];
    // SAFETY: The buffer has room for `count` samples.
    let read =
        unsafe { GetPointerTouchInfoHistory(pointer, &mut count, Some(history.as_mut_ptr())) };
    history.truncate(read.log_err().map_or(0, |()| count as usize));
    history
}

/// Converts the performance counter, which stamps the samples, to an [`Instant`].
struct SampleClock {
    now: Instant,
    counter: i64,
}

impl SampleClock {
    fn now() -> Self {
        let mut counter = 0;
        // SAFETY: `counter` is writable.
        unsafe { QueryPerformanceCounter(&mut counter) }.log_err();
        Self {
            now: Instant::now(),
            counter,
        }
    }

    fn instant(&self, counter: u64) -> Instant {
        let ticks = (self.counter as u64).saturating_sub(counter);
        duration_from_qpc(ticks, *QPC_TICKS_PER_SECOND)
            .and_then(|age| self.now.checked_sub(age))
            .unwrap_or(self.now)
    }
}
