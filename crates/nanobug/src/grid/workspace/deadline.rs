//! One monotonic clock for workspace commands, pending keys and plugin checks.
use gpui::BackgroundExecutor;
use std::time::{Duration, Instant};

pub(super) fn timeout(
    executor: &BackgroundExecutor,
    deadline: Instant,
) -> impl Future<Output = ()> + use<> {
    let executor = executor.clone();
    wait_until(deadline, Instant::now, move |delay| executor.timer(delay))
}

async fn wait_until<T: Future<Output = ()>>(
    deadline: Instant,
    now: impl Fn() -> Instant,
    wait: impl Fn(Duration) -> T,
) {
    loop {
        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            return;
        }
        // A platform timer can round down. Avoid a tight loop on the final tick.
        wait(remaining.max(Duration::from_millis(1))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        future::ready,
        pin::pin,
        task::{Context, Waker},
    };

    #[test]
    fn an_early_timer_wake_cannot_finish_a_save_check_or_format_job() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(1);
        let now = Cell::new(start);
        let timer = |delay| {
            let at = now.get();
            if at == start {
                now.set(deadline - Duration::from_nanos(59_400));
            } else {
                assert!(delay >= Duration::from_millis(1));
                now.set(at + delay);
            }
            ready(())
        };
        let future = pin!(wait_until(deadline, || now.get(), timer));
        assert!(
            future
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        );
        assert!(
            now.get() >= deadline,
            "timer returned too soon by {:?}",
            deadline - now.get()
        );
    }
}
