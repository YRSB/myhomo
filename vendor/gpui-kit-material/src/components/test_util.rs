//! Shared headless drawing and motion-settling helpers for component tests.
use gpui::VisualTestContext;
use std::time::Duration;

/// Refresh and draw one frame, discarding the painted scene.
pub(crate) fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// Refresh, draw one frame, and drain deferred tasks.
pub(crate) fn draw_parked(cx: &mut VisualTestContext) {
    draw(cx);
    cx.run_until_parked();
}

/// Run `count` parked draw passes (for layout-dependent deferrals).
pub(crate) fn draw_parked_times(cx: &mut VisualTestContext, count: usize) {
    for _ in 0..count {
        draw_parked(cx);
    }
}

/// Draw once, advance the test clock by 2 seconds, and draw again to settle springs.
pub(crate) fn settle(cx: &mut VisualTestContext) {
    settle_after(cx, Duration::from_secs(2));
}

/// Draw once, advance the test clock by `duration`, and draw again.
pub(crate) fn settle_after(cx: &mut VisualTestContext, duration: Duration) {
    draw(cx);
    cx.executor().advance_clock(duration);
    draw(cx);
}

/// Advance by `step` and draw, repeated `steps` times.
pub(crate) fn settle_steps(cx: &mut VisualTestContext, steps: usize, step: Duration) {
    for _ in 0..steps {
        cx.executor().advance_clock(step);
        draw(cx);
    }
}
