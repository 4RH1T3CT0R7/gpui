use crate::{App, Application};
use anyhow::Result;
use std::{
    cell::{Cell, RefCell},
    fmt,
    mem::DropGuard,
    panic::Location,
    rc::Rc,
};

/// External access to the application. Mutations enter an `App::update`
/// unless configuring an unlaunched application or running shutdown.
pub(crate) struct AppCell {
    app: RefCell<App>,
    borrow_origin: Cell<Option<BorrowOrigin>>,
}

type BorrowOrigin = (&'static Location<'static>, &'static str);

struct AppBorrowError {
    attempted: BorrowOrigin,
    origin: Option<BorrowOrigin>,
}

impl fmt::Display for AppBorrowError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            attempted: (attempted, kind),
            origin,
        } = self;
        write!(
            formatter,
            "RefCell already borrowed: attempted {kind} App borrow at {attempted}; "
        )?;
        match origin {
            Some((origin, existing_kind)) => write!(
                formatter,
                "existing {existing_kind} borrow group began at {origin}"
            ),
            None => write!(formatter, "origin unavailable"),
        }
    }
}

impl fmt::Debug for AppBorrowError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for AppBorrowError {}

impl AppCell {
    pub(super) fn new(app: App) -> Self {
        Self {
            app: RefCell::new(app),
            borrow_origin: Cell::new(None),
        }
    }

    #[track_caller]
    pub(crate) fn read<R>(&self, read: impl FnOnce(&App) -> R) -> R {
        self.try_read(read).unwrap()
    }

    #[track_caller]
    pub(crate) fn try_read<R>(&self, read: impl FnOnce(&App) -> R) -> Result<R> {
        let attempted = (Location::caller(), "shared");
        let starts_borrow_group = self.app.try_borrow_mut().is_ok();
        let app = self.app.try_borrow().map_err(|_| AppBorrowError {
            attempted,
            origin: self.borrow_origin.get(),
        })?;
        if starts_borrow_group {
            self.borrow_origin.set(Some(attempted));
        }
        let _trace = trace_borrow();
        Ok(read(&app))
    }

    #[track_caller]
    pub(crate) fn update<R>(&self, update: impl FnOnce(&mut App) -> R) -> R {
        self.try_update(update).unwrap()
    }

    #[track_caller]
    pub(crate) fn try_update<R>(&self, update: impl FnOnce(&mut App) -> R) -> Result<R> {
        self.try_with_mut(|cx| cx.update(update))
    }

    #[track_caller]
    pub(super) fn try_shutdown(&self) -> bool {
        self.try_with_mut(App::shutdown).is_ok()
    }

    pub(crate) fn callback(
        self: &Rc<Self>,
        mut update: impl FnMut(&mut App) + 'static,
    ) -> Box<dyn FnMut()> {
        let app = Rc::downgrade(self);
        Box::new(move || {
            if let Some(app) = app.upgrade() {
                app.update(&mut update);
            }
        })
    }

    #[track_caller]
    fn try_with_mut<R>(&self, f: impl FnOnce(&mut App) -> R) -> Result<R> {
        let attempted = (Location::caller(), "mutable");
        let mut app = self.app.try_borrow_mut().map_err(|_| AppBorrowError {
            attempted,
            origin: self.borrow_origin.get(),
        })?;
        self.borrow_origin.set(Some(attempted));
        let _trace = trace_borrow();
        Ok(f(&mut app))
    }
}

impl Application {
    #[track_caller]
    pub(super) fn configure(&self, configure: impl FnOnce(&mut App)) {
        self.0.try_with_mut(configure).unwrap();
    }
}

fn trace_borrow() -> Option<impl Drop> {
    option_env!("TRACK_THREAD_BORROWS")?;
    let thread_id = std::thread::current().id();
    eprintln!("borrowed {thread_id:?}");
    Some(DropGuard::new(thread_id, |thread_id| {
        eprintln!("dropped borrow from {thread_id:?}");
    }))
}
