use crate::{
    Action, AnyWindowHandle, App, AppContext, Application, ApplicationHandle, AssetSource,
    AsyncApp, AvailableSpace, BackgroundExecutor, Bounds, Capslock, ClipboardItem, Decorations,
    DisplayId, Element, Empty, EventEmitter, ForegroundExecutor, Global, GlobalContext, InputEvent,
    Keystroke, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Platform, PlatformTextSystem, Point, Render, Result, SharedString, Size,
    SystemNotification, SystemNotificationResponse, Task, TestDispatcher, TextSystem, Window,
    WindowBounds, WindowContext, WindowHandle, WindowOptions, WindowVisibility,
    platform::{TestPlatform, TestWindow},
};
use anyhow::{anyhow, bail};
use futures::{Stream, StreamExt, channel::oneshot};

use std::{
    cell::RefCell, future::Future, ops::Deref, path::PathBuf, rc::Rc, sync::Arc, time::Duration,
};

pub(super) fn start_test_app(
    platform: Rc<dyn Platform>,
    assets: Arc<dyn AssetSource>,
) -> (ApplicationHandle, Arc<TextSystem>) {
    let application = Application::with_platform(platform)
        .with_shared_assets(assets)
        .with_http_client(http_client::FakeHttpClient::with_404_response())
        .with_quit_mode(crate::QuitMode::Explicit);
    let text_system = application.text_system();
    let handle = application.run_embedded(|_| {});
    (handle, text_system)
}

fn quit_test_app(app: &ApplicationHandle) {
    let executor = app.read(|cx| {
        cx.quit();
        cx.background_executor().clone()
    });
    executor.run_until_parked();
}

/// Standalone harnesses have no test macro to drive teardown. Keep the app
/// running until the last cloned context or window releases its owner.
#[derive(derive_more::Deref)]
pub(super) struct StandaloneApp(pub(super) ApplicationHandle);

impl Drop for StandaloneApp {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            quit_test_app(&self.0);
        }
    }
}

/// Simulated windows start inactive, but successive test frames need not be
/// separated by any clock time. Explicit window options still control pacing.
pub(super) fn test_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        inactive_frame_interval: None,
        ..Default::default()
    }
}

/// A context for driving an embedded application with a deterministic scheduler.
/// `#[gpui::test]` handles teardown. When constructing one manually, call
/// [`Self::quit`] after the test to run cleanup and shutdown callbacks.
#[derive(Clone)]
pub struct TestAppContext {
    #[doc(hidden)]
    pub background_executor: BackgroundExecutor,
    #[doc(hidden)]
    pub foreground_executor: ForegroundExecutor,
    #[doc(hidden)]
    pub dispatcher: TestDispatcher,
    test_platform: Rc<TestPlatform>,
    text_system: Arc<TextSystem>,
    fn_name: Option<&'static str>,
    on_quit: Rc<RefCell<Vec<Box<dyn FnOnce() + 'static>>>>,
    app: ApplicationHandle,
}

impl AppContext for TestAppContext {
    fn read_app<R>(&self, read: impl FnOnce(&App) -> R) -> R {
        self.read(read)
    }

    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R {
        self.update(update)
    }
}

impl TestAppContext {
    /// The embedded application driven by this context.
    pub fn application_handle(&self) -> &ApplicationHandle {
        &self.app
    }

    /// Sets the raster decoder for subsequent loads without evicting cached images.
    pub fn set_image_decoder(&mut self, decoder: Arc<dyn crate::ImageDecoder>) {
        self.update(|cx| cx.set_image_decoder(decoder));
    }

    /// Sets the runtime identity used by this test's application.
    pub fn set_platform_info(&mut self, platform_info: crate::PlatformInfo) {
        self.test_platform.platform_info.set(platform_info);
    }

    /// Creates a new `TestAppContext`. Usually you can rely on `#[gpui::test]` to do this for you.
    pub fn build(dispatcher: TestDispatcher, fn_name: Option<&'static str>) -> Self {
        let foreground_executor = dispatcher.new_session_executor();
        let platform = TestPlatform::new(foreground_executor);
        Self::build_with_platform(dispatcher, fn_name, platform)
    }

    /// Creates a test context backed by the provided platform text system.
    pub fn build_with_text_system(
        dispatcher: TestDispatcher,
        fn_name: Option<&'static str>,
        platform_text_system: Arc<dyn PlatformTextSystem>,
    ) -> Self {
        let foreground_executor = dispatcher.new_session_executor();
        let platform = TestPlatform::with_text_system(foreground_executor, platform_text_system);
        Self::build_with_platform(dispatcher, fn_name, platform)
    }

    fn build_with_platform(
        dispatcher: TestDispatcher,
        fn_name: Option<&'static str>,
        platform: Rc<TestPlatform>,
    ) -> Self {
        let foreground_executor = platform.foreground_executor();
        let background_executor = foreground_executor.background_executor();
        let (app, text_system) = start_test_app(platform.clone(), Arc::new(()));

        Self {
            app,
            background_executor,
            foreground_executor,
            dispatcher,
            test_platform: platform,
            text_system,
            fn_name,
            on_quit: Rc::new(RefCell::new(Vec::default())),
        }
    }

    /// Disables accessibility for subsequently created test windows.
    pub fn disable_accessibility(&mut self) {
        self.update(App::disable_accessibility);
    }

    /// Skip all drawing operations for the duration of this test.
    pub fn skip_drawing(&mut self) {
        self.update(App::skip_drawing);
    }

    /// Create a single TestAppContext, for non-multi-client tests
    pub fn single() -> Self {
        let dispatcher = TestDispatcher::new(0);
        Self::build(dispatcher, None)
    }

    /// The name of the test function that created this `TestAppContext`
    pub fn test_function_name(&self) -> Option<&'static str> {
        self.fn_name
    }

    /// Checks whether there have been any new path prompts received by the platform.
    pub fn did_prompt_for_new_path(&self) -> bool {
        self.test_platform.did_prompt_for_new_path()
    }

    /// Returns the number of active idle sleep prevention tokens.
    pub fn active_idle_sleep_preventions(&self) -> usize {
        self.test_platform.active_idle_sleep_preventions()
    }

    /// Sets the delay for subsequent idle sleep prevention acquisitions.
    pub fn set_idle_sleep_prevention_delay(&self, delay: Duration) {
        self.test_platform.set_idle_sleep_prevention_delay(delay);
    }

    /// Makes subsequent idle sleep prevention acquisitions fail or succeed.
    pub fn set_idle_sleep_prevention_fails(&self, fails: bool) {
        self.test_platform.set_idle_sleep_prevention_fails(fails);
    }

    /// returns a new `TestAppContext` re-using the same executors to interleave tasks.
    pub fn new_app(&self) -> TestAppContext {
        Self::build(self.dispatcher.clone(), self.fn_name)
    }

    /// Runs test cleanup callbacks, then shuts down the app. Both `#[gpui::test]`
    /// and `#[gpui::property_test]` call this during teardown.
    pub fn quit(&self) {
        for cleanup in self.on_quit.take() {
            cleanup();
        }
        quit_test_app(&self.app);
    }

    /// Register cleanup to run when the test ends.
    pub fn on_quit(&mut self, f: impl FnOnce() + 'static) {
        self.on_quit.borrow_mut().push(Box::new(f));
    }

    /// Schedules all windows to be redrawn.
    pub fn refresh(&mut self) -> Result<()> {
        self.update(App::refresh_windows);
        Ok(())
    }

    /// Returns an executor (for running tasks in the background)
    pub fn executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    /// Returns an executor (for running tasks on the main thread)
    pub fn foreground_executor(&self) -> &ForegroundExecutor {
        &self.foreground_executor
    }

    /// Gives you an `&mut App` for the duration of the closure
    pub fn update<R>(&self, f: impl FnOnce(&mut App) -> R) -> R {
        self.app.update(f)
    }

    /// Gives you an `&App` for the duration of the closure
    pub fn read<R>(&self, f: impl FnOnce(&App) -> R) -> R {
        self.app.read(f)
    }

    /// Opens a window sized to the simulated display.
    pub fn add_window<F, V>(&mut self, build_window: F) -> WindowHandle<V>
    where
        F: FnOnce(&mut Window, &mut Context<V>) -> V,
        V: 'static + Render,
    {
        // Some tests rely on the window size matching the bounds of the test display
        let bounds = self.read(|cx| Bounds::maximized(None, cx));
        self.app
            .open_window(test_window_options(bounds), |window, cx| {
                cx.new(|cx| build_window(window, cx))
            })
            .unwrap()
    }

    /// Opens a new window with a specific size.
    ///
    /// Unlike `add_window` which uses maximized bounds, this allows controlling
    /// the window dimensions, which is important for layout-sensitive tests.
    pub fn open_window<F, V>(
        &mut self,
        window_size: Size<Pixels>,
        build_window: F,
    ) -> WindowHandle<V>
    where
        F: FnOnce(&mut Window, &mut Context<V>) -> V,
        V: 'static + Render,
    {
        self.app
            .open_window(
                test_window_options(Bounds {
                    origin: Point::default(),
                    size: window_size,
                }),
                |window, cx| cx.new(|cx| build_window(window, cx)),
            )
            .unwrap()
    }

    /// Adds a new window with no content.
    pub fn add_empty_window(&mut self) -> &mut VisualTestContext {
        let window = self.add_window(|_, _| Empty);
        let cx = VisualTestContext::from_window(*window.deref(), self).into_mut();
        cx.run_until_parked();
        cx
    }

    /// Adds a new window, and returns its root view and a `VisualTestContext` which can be used
    /// as a `Window` and `App` for the rest of the test. Typically you would shadow this context with
    /// the returned one. `let (view, cx) = cx.add_window_view(...);`
    pub fn add_window_view<F, V>(
        &mut self,
        build_root_view: F,
    ) -> (Entity<V>, &mut VisualTestContext)
    where
        F: FnOnce(&mut Window, &mut Context<V>) -> V,
        V: 'static + Render,
    {
        let window = self.add_window(build_root_view);
        let view = window.root(self).unwrap();
        let cx = VisualTestContext::from_window(*window.deref(), self).into_mut();
        cx.run_until_parked();

        // it might be nice to try and cleanup these at the end of each test.
        (view, cx)
    }

    /// returns the TextSystem
    pub fn text_system(&self) -> &Arc<TextSystem> {
        &self.text_system
    }

    /// Simulates writing to the platform clipboard
    pub fn write_to_clipboard(&self, item: ClipboardItem) {
        self.test_platform.write_to_clipboard(item)
    }

    /// Simulates reading from the platform clipboard.
    /// This will return the most recent value from `write_to_clipboard`.
    pub fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.test_platform.read_from_clipboard()
    }

    /// Simulates choosing a File in the platform's "Open" dialog.
    pub fn simulate_new_path_selection(
        &self,
        select_path: impl FnOnce(&std::path::Path) -> Option<std::path::PathBuf>,
    ) {
        self.test_platform.simulate_new_path_selection(select_path);
    }

    /// Simulates responding to a `prompt_for_paths` ("Open") dialog.
    pub fn simulate_path_prompt_response(
        &self,
        select_paths: impl FnOnce(&crate::PathPromptOptions) -> Option<Vec<std::path::PathBuf>>,
    ) {
        self.test_platform
            .simulate_path_prompt_response(select_paths);
    }

    /// Returns true if there's a path selection dialog pending.
    pub fn did_prompt_for_paths(&self) -> bool {
        self.test_platform.did_prompt_for_paths()
    }

    /// Simulates clicking a button in an platform-level alert dialog.
    #[track_caller]
    pub fn simulate_prompt_answer(&self, button: &str) {
        self.test_platform.simulate_prompt_answer(button);
    }

    /// Returns true if there's an alert dialog open.
    pub fn has_pending_prompt(&self) -> bool {
        self.test_platform.has_pending_prompt()
    }

    /// Returns true if there's an alert dialog open.
    pub fn pending_prompt(&self) -> Option<(String, String)> {
        self.test_platform.pending_prompt()
    }

    /// All the urls that have been opened with cx.open_url() during this test.
    pub fn opened_url(&self) -> Option<String> {
        self.test_platform.opened_url.borrow().clone()
    }

    /// The path that was opened with cx.open_with_system() during this test.
    pub fn opened_path(&self) -> Option<PathBuf> {
        self.test_platform.opened_path.borrow().clone()
    }

    /// Returns the application identity configured during this test.
    pub fn app_identity(&self) -> Option<(SharedString, SharedString)> {
        self.test_platform.app_identity()
    }

    /// Returns all system notifications shown during this test, in order.
    pub fn shown_system_notifications(&self) -> Vec<SystemNotification> {
        self.test_platform.shown_system_notifications()
    }

    /// Returns the system notifications currently delivered by the test platform.
    pub fn delivered_system_notifications(&self) -> Vec<SystemNotification> {
        self.test_platform.delivered_system_notifications()
    }

    /// Returns the tags of all system notifications dismissed during this test, in order.
    pub fn dismissed_system_notifications(&self) -> Vec<SharedString> {
        self.test_platform.dismissed_system_notifications()
    }

    /// Simulates the user activating a system notification.
    pub fn simulate_system_notification_response(&self, response: SystemNotificationResponse) {
        self.test_platform
            .simulate_system_notification_response(response);
    }

    /// Simulates the user resizing the window to the new size.
    pub fn simulate_window_resize(&self, window_handle: AnyWindowHandle, size: Size<Pixels>) {
        self.test_window(window_handle).simulate_resize(size);
    }

    /// Simulates a change in whether the platform is presenting the window.
    pub fn simulate_window_visibility_change(
        &self,
        window_handle: AnyWindowHandle,
        visibility: WindowVisibility,
    ) {
        self.test_window(window_handle)
            .simulate_visibility_change(visibility);
    }

    /// Simulates the platform changing how the window is decorated.
    pub fn simulate_window_decorations_change(
        &self,
        window_handle: AnyWindowHandle,
        decorations: Decorations,
    ) {
        self.test_window(window_handle)
            .simulate_decorations_change(decorations);
    }

    /// Simulates connecting a display.
    pub fn simulate_display_added(
        &self,
        display_id: DisplayId,
        refresh_interval: Option<std::time::Duration>,
    ) {
        self.test_platform
            .simulate_display_added(display_id, refresh_interval);
    }

    #[cfg(test)]
    pub(crate) fn test_platform(&self) -> &TestPlatform {
        &self.test_platform
    }

    /// Simulates disconnecting a display.
    pub fn simulate_display_removed(&self, display_id: DisplayId) {
        self.test_platform.simulate_display_removed(display_id);
    }

    /// Simulates a connected display changing its refresh interval.
    pub fn simulate_display_refresh_interval_change(
        &self,
        display_id: DisplayId,
        refresh_interval: Option<std::time::Duration>,
    ) {
        self.test_platform
            .simulate_display_refresh_interval_change(display_id, refresh_interval);
    }

    /// Simulates visible viewport changes without resizing the window's layout area.
    pub fn simulate_window_visual_viewport_change(
        &self,
        window_handle: AnyWindowHandle,
        bounds: Bounds<Pixels>,
    ) {
        self.test_window(window_handle)
            .simulate_visual_viewport_change(bounds);
    }

    /// Simulates the window moving to a display with a different scale factor.
    pub fn simulate_window_scale_factor_change(
        &self,
        window_handle: AnyWindowHandle,
        scale_factor: f32,
    ) {
        self.test_window(window_handle)
            .simulate_scale_factor_change(scale_factor);
    }

    /// Receives the executable path and arguments from the next restart request.
    pub fn expect_restart(&self) -> oneshot::Receiver<(Option<PathBuf>, Vec<std::ffi::OsString>)> {
        self.test_platform.expect_restart()
    }

    /// Returns all windows open in the test.
    pub fn windows(&self) -> Vec<AnyWindowHandle> {
        self.read(App::windows)
    }

    /// Run the given task on the main thread.
    #[track_caller]
    pub fn spawn<Fut, R>(&self, f: impl FnOnce(AsyncApp) -> Fut) -> Task<R>
    where
        Fut: Future<Output = R> + 'static,
        R: 'static,
    {
        self.foreground_executor.spawn(f(self.to_async()))
    }

    /// Runs synchronous work on the test thread by default. If the closure must
    /// wait for another scheduled task, call `cx.executor().allow_blocking_threads()`
    /// first (native tests only). Enabling parking alone does not move the closure.
    #[track_caller]
    pub fn spawn_blocking<R: Send + 'static>(
        &self,
        work: impl FnOnce() -> R + Send + 'static,
    ) -> Task<R> {
        self.background_executor.spawn_blocking(work)
    }

    /// true if the given global is defined
    pub fn has_global<G: Global>(&self) -> bool {
        self.read(App::has_global::<G>)
    }

    /// runs the given closure with a reference to the global
    /// panics if `has_global` would return false.
    pub fn read_global<G: Global, R>(&self, read: impl FnOnce(&G, &App) -> R) -> R {
        self.app.read_global(read)
    }

    /// runs the given closure with a reference to the global (if set)
    pub fn try_read_global<G: Global, R>(&self, read: impl FnOnce(&G, &App) -> R) -> Option<R> {
        self.read(|cx| Some(read(cx.try_global()?, cx)))
    }

    /// sets the global in this context.
    pub fn set_global<G: Global>(&mut self, global: G) {
        self.update(|cx| cx.set_global(global))
    }

    /// updates the global in this context. (panics if `has_global` would return false)
    pub fn update_global<G: Global, R>(&mut self, update: impl FnOnce(&mut G, &mut App) -> R) -> R {
        self.update(|cx| cx.update_global(update))
    }

    /// Returns an `AsyncApp` which can be used to run tasks that expect to be on a background
    /// thread on the current thread in tests.
    pub fn to_async(&self) -> AsyncApp {
        self.app.to_async()
    }

    /// Drain ready tasks, deliver one scheduled frame per window, then drain
    /// tasks started by those frames. Follow-up frames wait for the next call.
    /// Use `cx.executor().run_until_parked()` to drain tasks without a display tick.
    pub fn run_until_parked(&self) {
        self.test_platform.run_until_parked();
    }

    /// Simulate dispatching an action to the currently focused node in the window.
    pub fn dispatch_action<A>(&mut self, window: AnyWindowHandle, action: A)
    where
        A: Action,
    {
        window
            .update(self, |_, window, cx| {
                window.dispatch_action(action.boxed_clone(), cx)
            })
            .unwrap();

        self.run_until_parked()
    }

    /// Types a space-separated sequence of keystrokes, such as `"cmd-k left"`,
    /// and runs the background executor until it's parked.
    pub fn simulate_keystrokes(&mut self, window: AnyWindowHandle, keystrokes: &str) {
        let os = self.read(|cx| cx.platform_info().os);
        for keystroke in keystrokes
            .split(' ')
            .map(|source| Keystroke::parse_with_os(source, os))
            .map(Result::unwrap)
        {
            self.dispatch_keystroke(window, keystroke);
        }

        self.run_until_parked()
    }

    /// simulate_input takes a string of text to type.
    /// cx.simulate_input("abc")
    /// will type abc into your current editor
    /// This will also run the background executor until it's parked.
    pub fn simulate_input(&mut self, window: AnyWindowHandle, input: &str) {
        let os = self.read(|cx| cx.platform_info().os);
        for keystroke in input
            .split("")
            .map(|source| Keystroke::parse_with_os(source, os))
            .map(Result::unwrap)
        {
            self.dispatch_keystroke(window, keystroke);
        }

        self.run_until_parked()
    }

    /// dispatches a single Keystroke (see also `simulate_keystrokes` and `simulate_input`)
    pub fn dispatch_keystroke(&mut self, window: AnyWindowHandle, keystroke: Keystroke) {
        self.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(keystroke, cx)
        })
        .unwrap();
    }

    /// Returns the `TestWindow` backing the given handle.
    pub(crate) fn test_window(&self, window: AnyWindowHandle) -> TestWindow {
        self.test_platform.window(window).expect("window not found")
    }

    /// Returns a stream of notifications whenever the Entity is updated.
    pub fn notifications<T: 'static>(
        &mut self,
        entity: &Entity<T>,
    ) -> impl Stream<Item = ()> + use<T> {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        self.update(|cx| {
            cx.observe(entity, {
                let tx = tx.clone();
                move |_, _| {
                    let _ = tx.unbounded_send(());
                }
            })
            .detach();
            cx.observe_release(entity, move |_, _| tx.close_channel())
                .detach()
        });
        rx
    }

    /// Returns a stream of events emitted by the given Entity.
    pub fn events<Evt, T: 'static + EventEmitter<Evt>>(
        &mut self,
        entity: &Entity<T>,
    ) -> futures::channel::mpsc::UnboundedReceiver<Evt>
    where
        Evt: 'static + Clone,
    {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        entity
            .update(self, |_, cx: &mut Context<T>| {
                cx.subscribe(entity, move |_entity, _handle, event, _cx| {
                    let _ = tx.unbounded_send(event.clone());
                })
            })
            .detach();
        rx
    }

    /// Runs until the given condition becomes true. (Prefer `run_until_parked` if you
    /// don't need to jump in at a specific time).
    pub async fn condition<T: 'static>(
        &mut self,
        entity: &Entity<T>,
        mut predicate: impl FnMut(&mut T, &mut Context<T>) -> bool,
    ) {
        let timer = self.executor().timer(Duration::from_secs(3));
        let mut notifications = self.notifications(entity);

        use futures::FutureExt as _;
        use futures_concurrency::future::Race as _;

        (
            async {
                loop {
                    if entity.update(self, &mut predicate) {
                        return Ok(());
                    }

                    if notifications.next().await.is_none() {
                        bail!("entity dropped")
                    }
                }
            },
            timer.map(|_| Err(anyhow!("condition timed out"))),
        )
            .race()
            .await
            .unwrap();
    }

    /// Set a name for this App.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_name(&mut self, name: &'static str) {
        self.update(|cx| cx.set_name(name))
    }
}

impl<T: 'static> Entity<T> {
    /// Block until the next event is emitted by the entity, then return it.
    pub fn next_event<Event>(&self, cx: &mut TestAppContext) -> impl Future<Output = Event>
    where
        Event: Send + Clone + 'static,
        T: EventEmitter<Event>,
    {
        let (tx, rx) = oneshot::channel();
        let mut tx = Some(tx);
        let subscription = self.update(cx, |_, cx| {
            cx.subscribe(self, move |_, _, event, _| {
                if let Some(tx) = tx.take() {
                    _ = tx.send(event.clone());
                }
            })
        });

        async move {
            let event = rx.await.expect("no event emitted");
            drop(subscription);
            event
        }
    }
}

impl<V: 'static> Entity<V> {
    /// Returns a future that resolves when the view is next updated.
    pub fn next_notification(
        &self,
        advance_clock_by: Duration,
        cx: &TestAppContext,
    ) -> impl Future<Output = ()> {
        use postage::prelude::{Sink as _, Stream as _};

        let (mut tx, mut rx) = postage::mpsc::channel(1);
        let subscription = cx.update(|cx| {
            cx.observe(self, move |_, _| {
                tx.try_send(()).ok();
            })
        });

        cx.executor().advance_clock(advance_clock_by);

        async move {
            rx.recv()
                .await
                .expect("entity dropped while test was waiting for its next notification");
            drop(subscription);
        }
    }
}

impl<V> Entity<V> {
    /// Returns a future that resolves when the condition becomes true.
    pub fn condition<Evt>(
        &self,
        cx: &TestAppContext,
        mut predicate: impl FnMut(&V, &App) -> bool,
    ) -> impl Future<Output = ()>
    where
        Evt: 'static,
        V: EventEmitter<Evt>,
    {
        use postage::prelude::{Sink as _, Stream as _};

        let (tx, mut rx) = postage::mpsc::channel(1024);

        let subscriptions = cx.update(|cx| {
            (
                cx.observe(self, {
                    let mut tx = tx.clone();
                    move |_, _| {
                        tx.blocking_send(()).ok();
                    }
                }),
                cx.subscribe(self, {
                    let mut tx = tx;
                    move |_, _: &Evt, _| {
                        tx.blocking_send(()).ok();
                    }
                }),
            )
        });

        let app = cx.app.clone();
        let handle = self.downgrade();

        async move {
            loop {
                if handle
                    .upgrade()
                    .expect("view dropped with pending condition")
                    .read_with(&app, &mut predicate)
                {
                    break;
                }

                rx.recv()
                    .await
                    .expect("view dropped with pending condition");
            }
            drop(subscriptions);
        }
    }
}

use derive_more::{Deref, DerefMut};

use super::{Context, Entity};
#[derive(Deref, DerefMut, Clone)]
/// A VisualTestContext is the test-equivalent of a `Window` and `App`. It allows you to
/// run window-specific test code. It can be dereferenced to a `TextAppContext`.
pub struct VisualTestContext {
    #[deref]
    #[deref_mut]
    /// cx is the original TestAppContext (you can more easily access this using Deref)
    pub cx: TestAppContext,
    window: AnyWindowHandle,
}

impl VisualTestContext {
    /// Provides a `Window` and `App` for the duration of the closure.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .expect("window was unexpectedly closed")
    }

    /// Creates a new VisualTestContext. You would typically shadow the passed in
    /// TestAppContext with this, as this is typically more useful.
    /// `let cx = VisualTestContext::from_window(window, cx);`
    pub fn from_window(window: AnyWindowHandle, cx: &TestAppContext) -> Self {
        Self {
            cx: cx.clone(),
            window,
        }
    }

    /// Drain ready tasks and deliver one display tick, as in [`TestAppContext::run_until_parked`].
    pub fn run_until_parked(&self) {
        self.cx.run_until_parked();
    }

    /// Dispatch the action to the currently focused node.
    pub fn dispatch_action<A>(&mut self, action: A)
    where
        A: Action,
    {
        self.cx.dispatch_action(self.window, action)
    }

    /// Read the title off the window (set by `Window#set_window_title`)
    pub fn window_title(&mut self) -> Option<String> {
        self.cx.test_window(self.window).title()
    }

    /// Read the document path off the window (set by `Window#set_document_path`)
    pub fn document_path(&mut self) -> Option<std::path::PathBuf> {
        self.cx.test_window(self.window).document_path()
    }

    /// Read the last previewed file and its dismiss keystrokes off the window
    /// (set by `Window#preview_file`)
    pub fn previewed_file(
        &mut self,
    ) -> Option<(std::path::PathBuf, Vec<crate::KeybindingKeystroke>)> {
        self.cx.test_window(self.window).previewed_file()
    }

    /// Simulate a sequence of keystrokes `cx.simulate_keystrokes("cmd-p escape")`
    /// Automatically runs until parked.
    pub fn simulate_keystrokes(&mut self, keystrokes: &str) {
        self.cx.simulate_keystrokes(self.window, keystrokes)
    }

    /// Simulate typing text `cx.simulate_input("hello")`
    /// Automatically runs until parked.
    pub fn simulate_input(&mut self, input: &str) {
        self.cx.simulate_input(self.window, input)
    }

    /// Simulate a mouse move event to the given point
    pub fn simulate_mouse_move(
        &mut self,
        position: Point<Pixels>,
        button: impl Into<Option<MouseButton>>,
        modifiers: Modifiers,
    ) {
        self.simulate_event(MouseMoveEvent {
            position,
            modifiers,
            pressed_button: button.into(),
        })
    }

    /// Simulate a mouse down event to the given point
    pub fn simulate_mouse_down(
        &mut self,
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
    ) {
        self.simulate_event(MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        })
    }

    /// Simulate a mouse up event to the given point
    pub fn simulate_mouse_up(
        &mut self,
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
    ) {
        self.simulate_event(MouseUpEvent {
            position,
            modifiers,
            button,
            click_count: 1,
        })
    }

    /// Simulate a primary mouse click at the given point
    pub fn simulate_click(&mut self, position: Point<Pixels>, modifiers: Modifiers) {
        self.simulate_event(MouseDownEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        });
        self.simulate_event(MouseUpEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
        });
    }

    /// Simulate a modifiers changed event
    pub fn simulate_modifiers_change(&mut self, modifiers: Modifiers) {
        self.simulate_event(ModifiersChangedEvent {
            modifiers,
            capslock: Capslock { on: false },
        })
    }

    /// Simulate a capslock changed event
    pub fn simulate_capslock_change(&mut self, on: bool) {
        self.simulate_event(ModifiersChangedEvent {
            modifiers: Modifiers::none(),
            capslock: Capslock { on },
        })
    }

    /// Simulates the user resizing the window to the new size.
    pub fn simulate_resize(&self, size: Size<Pixels>) {
        self.simulate_window_resize(self.window, size)
    }

    /// Simulates a change in whether the platform is presenting this window.
    pub fn simulate_visibility_change(&self, visibility: WindowVisibility) {
        self.simulate_window_visibility_change(self.window, visibility);
    }

    /// Simulates the window moving to a display with a different scale factor.
    pub fn simulate_scale_factor_change(&self, scale_factor: f32) {
        self.simulate_window_scale_factor_change(self.window, scale_factor)
    }

    /// Returns the bounds of the element with the given debug selector.
    ///
    /// Returns `None` in builds without `debug_assertions`, which don't record
    /// selectors; see [`crate::InteractiveElement::debug_selector`].
    pub fn debug_bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>> {
        self.update(|window, _| window.debug_bounds(selector))
    }

    /// Simulates a screen reader connecting to this window.
    pub fn simulate_accessibility_activation(&mut self) {
        self.test_window(self.window)
            .simulate_accessibility_activation();
        self.run_until_parked();
    }

    /// Deliver pending window work before painting the element so it remains
    /// the hit-test target for the next simulated event.
    pub fn draw<E>(
        &mut self,
        origin: Point<Pixels>,
        space: impl Into<Size<AvailableSpace>>,
        f: impl FnOnce(&mut Window, &mut App) -> E,
    ) -> (E::RequestLayoutState, E::PrepaintState)
    where
        E: Element,
    {
        self.test_window(self.window).simulate_scheduled_frame();
        self.update(|window, cx| window.draw_element_for_test(origin, space.into(), f, cx))
    }

    /// Simulate an event from the platform, e.g. a ScrollEvent
    /// Make sure you've called [VisualTestContext::draw] first!
    pub fn simulate_event<E: InputEvent>(&mut self, event: E) {
        self.test_window(self.window).simulate_scheduled_frame();
        self.test_window(self.window)
            .simulate_input(event.to_platform_input());
        self.run_until_parked();
    }

    /// Simulates the user blurring the window.
    pub fn deactivate_window(&mut self) {
        if Some(self.window) == self.test_platform.active_window() {
            self.test_platform.set_active_window(None)
        }
        self.run_until_parked();
    }

    /// Simulates the user closing the window.
    /// Returns true if the window was closed.
    pub fn simulate_close(&mut self) -> bool {
        self.test_window(self.window).simulate_should_close()
    }

    /// Get an &mut VisualTestContext (which is mostly what you need to pass to other methods).
    /// This method internally retains the VisualTestContext until the end of the test.
    pub fn into_mut(self) -> &'static mut Self {
        let ptr = Box::into_raw(Box::new(self));
        // safety: on_quit will be called after the test has finished.
        // the executor will ensure that all tasks related to the test have stopped.
        // so there is no way for cx to be accessed after on_quit is called.
        // todo: This is unsound under stacked borrows (also tree borrows probably?)
        // the mutable reference invalidates `ptr` which is later used in the closure
        let cx = unsafe { &mut *ptr };
        cx.on_quit(move || unsafe {
            drop(Box::from_raw(ptr));
        });
        cx
    }
}

impl AppContext for VisualTestContext {
    fn read_app<R>(&self, read: impl FnOnce(&App) -> R) -> R {
        self.cx.read(read)
    }

    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R {
        self.cx.update(update)
    }

    fn update_for_entity_creation<R>(&mut self, create: impl FnOnce(&mut App) -> R) -> R {
        self.update(|_, cx| create(cx))
    }
}

impl WindowContext for VisualTestContext {
    type Result<T> = T;

    fn window_handle(&self) -> AnyWindowHandle {
        self.window
    }

    fn update_context_window<R>(&mut self, update: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.update(update)
    }

    fn update_window_entity<V: 'static, R>(
        &mut self,
        view: &Entity<V>,
        update: impl FnOnce(&mut V, &mut Window, &mut Context<V>) -> R,
    ) -> R {
        let view = view.clone();
        self.cx
            .with_window(view.entity_id(), |window, app| {
                view.update(app, |v, cx| update(v, window, cx))
            })
            .expect("entity has no current window; use `update` instead of `update_in`")
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        App, PathPromptOptions, SystemNotification, SystemNotificationAction,
        SystemNotificationResponse, TestAppContext,
    };
    use std::cell::{Cell, RefCell};
    use std::mem::DropGuard;
    use std::path::PathBuf;
    use std::rc::Rc;

    fn expect_shutdown(app: &App, check_cleanup: impl Fn() + 'static) {
        let completed = Rc::new(DropGuard::new(Cell::new(false), |completed| {
            assert!(
                completed.get() || std::thread::panicking(),
                "quit future was not polled"
            );
        }));
        app.on_app_quit(move |_| {
            check_cleanup();
            let completed = completed.clone();
            async move { completed.set(true) }
        })
        .detach();
    }

    fn expect_test_shutdown(cx: &mut TestAppContext) {
        let cleanup_ran = Rc::new(Cell::new(false));
        let flag = cleanup_ran.clone();
        cx.on_quit(move || flag.set(true));
        cx.read(|app| {
            expect_shutdown(app, move || {
                assert!(
                    cleanup_ran.get(),
                    "test cleanup must run before app shutdown"
                );
            })
        });
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    async fn spawn_blocking_can_wait_for_test_thread(cx: &mut TestAppContext) {
        let executor = cx.executor();
        let caller = std::thread::current().id();
        executor.allow_blocking_threads();
        assert_eq!(
            executor.spawn(async { std::thread::current().id() }).await,
            caller
        );
        let (started, ready) = futures::channel::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let worker_executor = executor.clone();
        let task = cx.spawn_blocking(move || {
            let worker = std::thread::current().id();
            assert!(!worker_executor.is_main_thread());
            started.send(worker).unwrap();
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        });
        executor.forbid_blocking_threads();
        assert_ne!(ready.await.unwrap(), caller);
        assert_eq!(
            cx.spawn_blocking(|| std::thread::current().id()).await,
            caller
        );
        release.send(42).unwrap();
        assert_eq!(task.await, 42);

        executor.allow_parking();
        assert_eq!(
            cx.spawn_blocking(|| std::thread::current().id()).await,
            caller
        );
        executor.forbid_parking();
    }

    #[gpui::test]
    async fn test_context_runs_shutdown(cx: &mut TestAppContext) {
        expect_test_shutdown(cx);
    }

    #[test]
    fn fallible_access_distinguishes_borrows_and_release() {
        use crate::AppAccessError;

        let dispatcher = crate::TestDispatcher::new(0);
        let platform = crate::platform::TestPlatform::new(dispatcher.foreground_executor());
        let handle = crate::Application::with_platform(platform).run_embedded(|_| {});
        let weak = handle.to_async();
        handle
            .try_read(|_| {
                weak.try_read(|_| ()).unwrap();
                assert!(matches!(
                    handle.try_update(|_| unreachable!()),
                    Err(AppAccessError::Borrowed { .. })
                ));
            })
            .unwrap();
        let flushed = Rc::new(Cell::new(false));
        weak.try_update(|cx| {
            assert!(matches!(
                weak.try_read(|_| unreachable!()),
                Err(AppAccessError::Borrowed { .. })
            ));
            let flushed = flushed.clone();
            cx.defer(move |_| flushed.set(true));
        })
        .unwrap();
        assert!(flushed.get());
        drop(handle);
        assert!(matches!(
            weak.try_read(|_| unreachable!()),
            Err(AppAccessError::Released)
        ));
        assert!(matches!(
            weak.try_update(|_| unreachable!()),
            Err(AppAccessError::Released)
        ));
    }

    #[test]
    fn application_installs_callbacks_at_launch() {
        let dispatcher = crate::TestDispatcher::new(0);
        let platform = crate::platform::TestPlatform::new(dispatcher.foreground_executor());
        let application = crate::Application::new_inaccessible(platform.clone());
        let text_system = application.text_system();
        let reopened = Rc::new(Cell::new(0));
        application.on_reopen(|_| panic!("replaced callback"));
        application.on_reopen({
            let reopened = reopened.clone();
            move |cx| {
                let reopened = reopened.clone();
                cx.defer(move |_| reopened.set(reopened.get() + 1));
            }
        });
        assert!(platform.app_lifecycle_callback.borrow().is_none());
        assert!(platform.reopen_callback.take().is_none());
        let handle = application.run_embedded(move |cx| {
            assert!(std::sync::Arc::ptr_eq(&text_system, cx.text_system()));
            assert!(cx.accessibility_force_disabled);
        });
        let mut reopen = platform.reopen_callback.take().unwrap();
        reopen();
        assert_eq!(reopened.get(), 1);
        drop(handle);
        reopen();
        assert_eq!(reopened.get(), 1);
    }

    #[test]
    fn test_platform_launches_an_embedded_application() {
        struct Launched;
        impl crate::Global for Launched {}

        let dispatcher = crate::TestDispatcher::new(0);
        let executor = dispatcher.foreground_executor();
        let platform = crate::platform::TestPlatform::new(executor);
        let handle = crate::Application::with_platform(platform).run_embedded(|cx| {
            cx.defer(|cx| cx.set_global(Launched));
        });
        handle.read(|cx| assert!(cx.has_global::<Launched>()));
    }

    #[gpui::test]
    fn display_change_flushes_effects(cx: &mut TestAppContext) {
        let flushed = Rc::new(Cell::new(false));
        let _subscription = cx.read(|cx| {
            let flushed = flushed.clone();
            cx.observe_displays(move |_, cx| {
                let flushed = flushed.clone();
                cx.defer(move |_| flushed.set(true));
            })
        });
        cx.simulate_display_added(crate::DisplayId::new(2), None);
        assert!(flushed.get());
    }

    #[gpui::test]
    fn scoped_access_batches_effects_and_allows_nested_reads(cx: &mut TestAppContext) {
        use crate::AppContext as _;

        struct Count(usize);
        impl crate::Global for Count {}

        let flushed = Rc::new(Cell::new(false));
        let mut app = cx.to_async();
        app.update_app(|cx| {
            cx.set_global(Count(1));
            let completed = flushed.clone();
            cx.update_app(|cx| cx.defer(move |_| completed.set(true)));
            assert!(!flushed.get());
        });
        assert!(flushed.get());
        cx.read_app(|_| {
            assert_eq!(app.read_global::<Count, _>(|count, _| count.0), 1);
        });
    }

    #[gpui::test]
    fn embedded_updates_flush_effects_and_reject_nested_windows(cx: &mut TestAppContext) {
        let app = cx.app.clone();
        let flushed = Rc::new(Cell::new(false));
        app.update(|cx| {
            let completed = flushed.clone();
            cx.defer(move |_| completed.set(true));
            assert!(!flushed.get());
            assert!(
                app.open_window(Default::default(), |_, _| -> crate::Entity<crate::Empty> {
                    panic!("nested window creation should not run the builder")
                })
                .is_err()
            );
        });
        assert!(flushed.get());
        assert!(cx.windows().is_empty());
    }

    #[test]
    fn standalone_test_app_quits_after_its_last_window_handle_drops() {
        let mut app = crate::TestApp::new();
        let window = app.open_window(|_, _| crate::Empty);
        let completed = Rc::new(Cell::new(false));
        app.read(|cx| {
            let completed = completed.clone();
            cx.on_app_quit(move |_| {
                let completed = completed.clone();
                async move { completed.set(true) }
            })
            .detach();
        });
        drop(app);
        assert!(!completed.get());
        drop(window);
        assert!(completed.get());
    }

    #[gpui::test]
    fn test_context_shares_the_application_text_system(cx: &mut TestAppContext) {
        cx.read(|app| assert!(std::sync::Arc::ptr_eq(cx.text_system(), app.text_system())));
    }

    #[gpui::test]
    fn quitting_during_an_update_runs_shutdown_afterwards(cx: &mut TestAppContext) {
        let completed = Rc::new(Cell::new(false));
        cx.update(|app| {
            let completed = completed.clone();
            app.on_app_quit(move |_cx| {
                let completed = completed.clone();
                #[cfg(not(target_family = "wasm"))]
                let app = _cx.to_async();
                async move {
                    #[cfg(not(target_family = "wasm"))]
                    {
                        assert!(matches!(
                            app.try_read(|_| unreachable!()),
                            Err(crate::AppAccessError::Quitting)
                        ));
                        assert!(matches!(
                            app.try_update(|_| unreachable!()),
                            Err(crate::AppAccessError::Quitting)
                        ));
                    }
                    completed.set(true);
                }
            })
            .detach();
            app.quit();
        });
        cx.run_until_parked();
        assert!(completed.get());
    }

    #[gpui::test]
    fn borrowed_app_runs_shutdown(cx: &mut App) {
        expect_shutdown(cx, || {});
    }

    #[gpui::property_test(config = proptest::test_runner::Config { cases: 1, ..Default::default() })]
    fn property_test_runs_shutdown(cx: &mut TestAppContext) {
        expect_test_shutdown(cx);
    }

    #[gpui::test]
    async fn test_open_with_system_and_register_url_scheme(cx: &mut TestAppContext) {
        let path = PathBuf::from("/tmp/gpui-test-platform");
        cx.update(|cx| cx.open_with_system(&path));
        assert_eq!(cx.opened_path(), Some(path));

        cx.update(|cx| cx.register_url_scheme("gpui-test-platform"))
            .await
            .expect("register_url_scheme should be a no-op in tests");
    }

    #[gpui::test]
    fn test_mobile_lifecycle_subscriptions(cx: &mut TestAppContext) {
        use crate::AppLifecyclePhase;

        let phases = Rc::new(RefCell::new(Vec::new()));
        let subscription = cx.update(|cx| {
            cx.on_app_lifecycle({
                let phases = phases.clone();
                move |phase, cx| {
                    phases.borrow_mut().push(phase);
                    cx.defer(|cx| {
                        cx.set_global(LifecycleObserved);
                    });
                }
            })
        });
        struct LifecycleObserved;
        impl crate::Global for LifecycleObserved {}

        let mut callback = cx
            .test_platform
            .app_lifecycle_callback
            .borrow_mut()
            .take()
            .expect("App registers the native lifecycle callback");
        for phase in [
            AppLifecyclePhase::Foreground,
            AppLifecyclePhase::Active,
            AppLifecyclePhase::Inactive,
            AppLifecyclePhase::Background,
            AppLifecyclePhase::Disconnected,
        ] {
            callback(phase);
        }
        assert_eq!(phases.borrow().len(), 5);
        assert_eq!(
            phases.borrow().last(),
            Some(&AppLifecyclePhase::Disconnected)
        );
        cx.read(|cx| assert!(cx.has_global::<LifecycleObserved>()));
        drop(subscription);
        callback(AppLifecyclePhase::Foreground);
        assert_eq!(phases.borrow().len(), 5);
    }

    #[gpui::test]
    fn test_memory_warning_subscriptions(cx: &mut TestAppContext) {
        let warnings = Rc::new(std::cell::Cell::new(0));
        let subscription = cx.update(|cx| {
            cx.on_memory_warning({
                let warnings = warnings.clone();
                move |_| warnings.set(warnings.get() + 1)
            })
        });
        let mut callback = cx
            .test_platform
            .memory_warning_callback
            .borrow_mut()
            .take()
            .expect("App registers the native memory warning callback");
        callback();
        callback();
        assert_eq!(warnings.get(), 2);
        drop(subscription);
        callback();
        assert_eq!(warnings.get(), 2);
    }

    #[gpui::test]
    async fn test_system_notifications_require_identity_and_replace_matching_tags(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            cx.show_system_notification(SystemNotification {
                tag: "thread-1".into(),
                title: "Task started".into(),
                body: "Running tests".into(),
                actions: Vec::new(),
            });
        });
        assert!(cx.shown_system_notifications().is_empty());
        assert!(cx.delivered_system_notifications().is_empty());

        cx.update(|cx| {
            cx.set_app_identity("com.example.tasks", "Tasks");
            cx.show_system_notification(SystemNotification {
                tag: "thread-1".into(),
                title: "Task started".into(),
                body: "Running tests".into(),
                actions: Vec::new(),
            });
            cx.show_system_notification(SystemNotification {
                tag: "thread-1".into(),
                title: "Task finished".into(),
                body: "All tests passed".into(),
                actions: vec![SystemNotificationAction {
                    id: "open".into(),
                    label: "Open".into(),
                }],
            });
        });

        assert_eq!(
            cx.app_identity(),
            Some(("com.example.tasks".into(), "Tasks".into()))
        );
        assert_eq!(cx.shown_system_notifications().len(), 2);
        assert_eq!(
            cx.delivered_system_notifications(),
            [SystemNotification {
                tag: "thread-1".into(),
                title: "Task finished".into(),
                body: "All tests passed".into(),
                actions: vec![SystemNotificationAction {
                    id: "open".into(),
                    label: "Open".into(),
                }],
            }]
        );

        cx.update(|cx| cx.dismiss_system_notification("thread-1").detach());
        assert!(cx.delivered_system_notifications().is_empty());
        assert_eq!(cx.dismissed_system_notifications(), ["thread-1"]);
    }

    #[gpui::test]
    async fn test_system_notification_body_and_action_responses(cx: &mut TestAppContext) {
        let responses = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            cx.on_system_notification_response({
                let responses = responses.clone();
                move |response, _cx| responses.borrow_mut().push(response)
            });
        });

        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: "thread-1".into(),
            action_id: None,
        });
        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: "thread-1".into(),
            action_id: Some("default".into()),
        });

        assert_eq!(
            responses.borrow().as_slice(),
            &[
                SystemNotificationResponse {
                    tag: "thread-1".into(),
                    action_id: None,
                },
                SystemNotificationResponse {
                    tag: "thread-1".into(),
                    action_id: Some("default".into()),
                },
            ]
        );
    }

    #[gpui::test]
    async fn test_system_notification_response_handler_can_be_replaced(cx: &mut TestAppContext) {
        let first_responses = Rc::new(RefCell::new(Vec::new()));
        let second_responses = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            cx.on_system_notification_response({
                let first_responses = first_responses.clone();
                move |response, _cx| first_responses.borrow_mut().push(response)
            });
            cx.on_system_notification_response({
                let second_responses = second_responses.clone();
                move |response, _cx| second_responses.borrow_mut().push(response)
            });
        });

        let response = SystemNotificationResponse {
            tag: "thread-1".into(),
            action_id: None,
        };
        cx.simulate_system_notification_response(response.clone());

        assert!(first_responses.borrow().is_empty());
        assert_eq!(second_responses.borrow().as_slice(), &[response]);
    }

    #[gpui::test]
    async fn test_system_notification_response_handler_can_reenter_app(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_app_identity("com.example.tasks", "Tasks");
            cx.show_system_notification(SystemNotification {
                tag: "thread-1".into(),
                title: "Task finished".into(),
                body: "All tests passed".into(),
                actions: Vec::new(),
            });
            cx.on_system_notification_response(|response, cx| {
                cx.defer(move |cx| cx.dismiss_system_notification(&response.tag).detach());
            });
        });

        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: "thread-1".into(),
            action_id: None,
        });

        assert!(cx.delivered_system_notifications().is_empty());
        assert_eq!(cx.dismissed_system_notifications(), ["thread-1"]);
    }

    #[gpui::test]
    async fn test_simulate_path_prompt_response(cx: &mut TestAppContext) {
        assert!(!cx.did_prompt_for_paths());

        let receiver = cx.update(|cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: true,
                prompt: None,
            })
        });
        assert!(cx.did_prompt_for_paths());

        let selected = vec![PathBuf::from("/a"), PathBuf::from("/b")];
        cx.simulate_path_prompt_response({
            let selected = selected.clone();
            move |options| {
                assert!(options.multiple);
                Some(selected)
            }
        });
        assert!(!cx.did_prompt_for_paths());

        let response = receiver.await.unwrap().unwrap();
        assert_eq!(response, Some(selected));
    }

    #[gpui::test]
    async fn test_simulate_path_prompt_cancellation(cx: &mut TestAppContext) {
        let receiver = cx.update(|cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            })
        });

        cx.simulate_path_prompt_response(|_options| None);

        let response = receiver.await.unwrap().unwrap();
        assert_eq!(response, None);
    }
}
