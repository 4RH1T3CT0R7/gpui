gpui_scheduler: `DedicatedExecutor` now submits directly to the session queue.
[Update custom schedulers](#migration) to start a session rather than spawning
a root task.

## Start a dedicated session

Replace `Scheduler::spawn_dedicated` and `Scheduler::spawn_dedicated_with`
with `Scheduler::start_dedicated_session`. Allocate a fresh session ID and
call `DedicatedExecutor::start_thread(self, session_id, options, initialize)`
instead of the free `spawn_dedicated_thread` helpers.
For a custom queue, use `DedicatedExecutor::from_dispatch` to enqueue
`SessionRunnable`s. Call `run()` on the session thread, even during shutdown,
so cancelled futures are destroyed there rather than inside a wake callback.

Applications can keep using `executor.dedicated().spawn(...)` or `.executor()`.
Dedicated task outputs now require `Send` but no longer need `Sync`.
Dropping a reusable executor schedules cleanup of parked work without
waiting for another wake. Panics from submitted futures propagate to their
awaiters rather than stopping the session.

`Task::downcast` has been removed. Dedicated tasks return their concrete
output directly. If you explicitly boxed a result as `dyn Any + Send + Sync`,
use `task.await.downcast::<T>()` and handle the result instead of calling
`task.downcast::<T>().await`.
