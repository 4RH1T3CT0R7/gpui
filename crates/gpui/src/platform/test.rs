#[cfg(any(test, feature = "test-support"))]
pub(super) mod dispatcher;
mod display;
mod platform;
mod window;

use display::TestDisplay;
pub(crate) use platform::TestPlatform;
use std::{cell::Cell, rc::Rc};
pub(crate) use window::TestWindow;

pub(super) fn request_quit(
    executor: &crate::ForegroundExecutor,
    callback: &Rc<Cell<Option<Box<dyn FnMut() -> bool>>>>,
) {
    let callback = callback.clone();
    executor
        .spawn(async move {
            if let Some(mut quit) = callback.take()
                && !quit()
            {
                callback.set(Some(quit));
            }
        })
        .detach();
}
