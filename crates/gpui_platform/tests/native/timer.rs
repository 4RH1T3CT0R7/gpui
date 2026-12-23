use std::{
    pin::pin,
    time::{Duration, Instant},
};

use crate::test;
use futures::{
    FutureExt,
    future::{Either, join_all, select},
};
use gpui::AsyncApp;

/// On the 15.6 ms clock tick of Windows the short timers end on the third tick, the long one on
/// the first or second. A busy machine can delay the short ones, so one win is enough.
#[test]
async fn three_1_ms_timers_in_a_row_can_beat_a_10_ms_timer(cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    for _ in 0..100 {
        let long = executor.timer(Duration::from_millis(10));
        let short = pin!(async {
            for _ in 0..3 {
                executor.timer(Duration::from_millis(1)).await;
            }
        });
        if let Either::Left(_) = select(short, long).await {
            return;
        }
    }
    panic!("the 10 ms timer won every race");
}

/// The delays are 0.1 ms apart, so that some of them end right after a clock tick.
#[test]
async fn timers_never_fire_early(cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let longest = executor.timer(Duration::MAX);
    let delays = (0..400).map(|step| Duration::from_nanos(1) + step * Duration::from_micros(100));
    join_all(delays.map(async |delay| {
        let start = Instant::now();
        executor.timer(delay).await;
        assert!(start.elapsed() >= delay, "{delay:?} timer fired early");
    }))
    .await;
    assert!(longest.now_or_never().is_none());
}
