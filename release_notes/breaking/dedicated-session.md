gpui_scheduler: `DedicatedExecutor` now submits directly to the session queue.
[Update custom schedulers](#migration) to start a session rather than spawning
a root task.

## Start a dedicated session

Replace `Scheduler::spawn_dedicated` and `Scheduler::spawn_dedicated_with`
with `Scheduler::start_dedicated_session`. Allocate a fresh session ID and
call `DedicatedExecutor::start_thread(self, session_id, options, initialize)`
instead of the free `spawn_dedicated_thread` helpers.

Applications can keep using `executor.dedicated().spawn(...)` or `.executor()`.
Dedicated task outputs now require `Send` but no longer need `Sync`.
