use std::time::Duration;

use kg_domain::{EventKind, NoticeSeverity};

use super::super::event::{AcpEvent, Timeout};
use super::super::transport::Progress;
use super::{IDLE_BUDGET, MAX_STARTUP, SLOW_START, Stop, Timing, max_startup_secs, watch};
use crate::runtime::Runtime;
use crate::test_support::TestAppContext;

fn runtime() -> (TestAppContext, Runtime) {
    let cx = TestAppContext::new();
    let handle = cx.runtime();
    (cx, handle)
}

fn timing_of(slow_start: Duration, idle_budget: Duration, max_startup: Duration) -> Timing {
    Timing {
        slow_start,
        idle_budget,
        max_startup,
    }
}

fn events() -> (
    async_channel::Sender<AcpEvent>,
    async_channel::Receiver<AcpEvent>,
) {
    async_channel::unbounded()
}

async fn timed_out(runtime: &Runtime, progress: Progress, timing: Timing) -> Timeout {
    let (events, _received) = events();
    match watch(
        std::future::pending::<Result<(), String>>(),
        progress,
        &events,
        runtime,
        timing,
    )
    .await
    {
        Err(Stop::Timeout(timeout)) => timeout,
        _ => panic!("expected a timeout"),
    }
}

#[test]
fn steady_progress_keeps_startup_alive_past_the_idle_budget() {
    let (cx, runtime) = runtime();
    let bg = cx.background_executor.clone();
    cx.foreground_executor.block_test(async {
        let progress = Progress::new();
        let (events, _received) = events();
        let ticking = progress.clone();
        let timer_rt = runtime.clone();
        let ticker = bg.spawn(async move {
            for _ in 0..8 {
                timer_rt.timer(Duration::from_millis(10)).await;
                ticking.bump();
            }
        });
        let work = async {
            ticker.await;
            Ok::<_, String>("opened")
        };
        let timing = timing_of(
            Duration::from_secs(10),
            Duration::from_millis(40),
            Duration::from_secs(2),
        );
        let result = watch(work, progress, &events, &runtime, timing).await;
        assert!(matches!(result, Ok("opened")));
    });
}

#[test]
fn silence_past_the_idle_budget_times_out() {
    let (cx, runtime) = runtime();
    cx.foreground_executor.block_test(async {
        let timing = timing_of(
            Duration::from_secs(10),
            Duration::from_millis(30),
            Duration::from_secs(2),
        );
        match timed_out(&runtime, Progress::new(), timing).await {
            Timeout::Idle(duration) => assert_eq!(duration, Duration::from_millis(30)),
            other @ Timeout::Max(_) => panic!("expected an idle timeout: {other}"),
        }
    });
}

#[test]
fn continuous_progress_still_stops_at_the_hard_cap() {
    let (cx, runtime) = runtime();
    let bg = cx.background_executor.clone();
    cx.foreground_executor.block_test(async {
        let progress = Progress::new();
        let ticking = progress.clone();
        let timer_rt = runtime.clone();
        let _ticker = bg.spawn(async move {
            loop {
                timer_rt.timer(Duration::from_millis(5)).await;
                ticking.bump();
            }
        });
        let timing = timing_of(
            Duration::from_secs(10),
            Duration::from_millis(100),
            Duration::from_millis(60),
        );
        match timed_out(&runtime, progress, timing).await {
            Timeout::Max(duration) => assert_eq!(duration, Duration::from_millis(60)),
            other @ Timeout::Idle(_) => panic!("expected the hard cap to fire: {other}"),
        }
    });
}

#[test]
fn slow_start_emits_one_info_notice() {
    let (cx, runtime) = runtime();
    cx.foreground_executor.block_test(async {
        let progress = Progress::new();
        let (events, received) = events();
        let timing = timing_of(
            Duration::from_millis(10),
            Duration::from_secs(2),
            Duration::from_secs(3),
        );
        let timer_rt = runtime.clone();
        let work = async move {
            timer_rt.timer(Duration::from_millis(50)).await;
            Ok::<_, String>(())
        };
        let result = watch(work, progress, &events, &runtime, timing).await;
        assert!(result.is_ok());
        let mut notices = Vec::new();
        while let Ok(event) = received.try_recv() {
            if let AcpEvent::Log(EventKind::Notice { severity, text }) = event {
                notices.push((severity, text));
            }
        }
        assert_eq!(
            notices,
            vec![(NoticeSeverity::Info, "Agent is still starting…".to_owned())]
        );
    });
}

#[test]
fn defaults_and_environment_override_are_bounded() {
    let timing = Timing::from_env();
    assert_eq!(
        (timing.slow_start, timing.idle_budget),
        (SLOW_START, IDLE_BUDGET)
    );
    assert_eq!(max_startup_secs(None), MAX_STARTUP.as_secs());
    assert_eq!(max_startup_secs(Some("abc")), MAX_STARTUP.as_secs());
    assert_eq!(max_startup_secs(Some("1")), 10);
    assert_eq!(max_startup_secs(Some("90")), 90);
    assert_eq!(max_startup_secs(Some("9999")), 600);
}
