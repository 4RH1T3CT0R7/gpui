gpui: `Application` now constructs the `App` and installs its platform callbacks
when `run` or `run_embedded` starts. The text system and executors remain
available during configuration.
