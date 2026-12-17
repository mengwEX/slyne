use crate::{State, ui::Tone};
use rune::{El, TextStyle, col, text};

// Integration seam: replace this view with the verified updater controls when that branch lands.
// This build deliberately doesn't start a network check or pretend an updater is installed.
pub(super) fn view(_: &State, t: Tone) -> El {
    col()
        .gap(7.)
        .child(
            text(format!(
                "{} {}",
                t.lang.text("Installed version"),
                env!("CARGO_PKG_VERSION")
            ))
            .font(TextStyle::new(13., 640.))
            .color(t.ink),
        )
        .child(
            text(
                t.lang
                    .text("Update checks are not available in this build."),
            )
            .font(TextStyle::new(13., 450.))
            .color(t.muted)
            .wrap(),
        )
}
