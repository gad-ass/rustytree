//! In the window: the question whether to look for newer versions, on the first screen, and the word of one in the last line.

use super::start::Stop;
use super::*;
use crate::updates::{self, Number};

/// Not while the window is being opened: that comes first.
const WAIT: Duration = Duration::from_secs(4);

#[derive(Default)]
pub(super) struct Newer {
    /// A program of its own: whoever has the add-on gets new versions from rustyfiles.
    own: bool,
    /// The question is there, or will be once nothing lies over it.
    asks: bool,
    counted: bool,
    found: Option<Number>,
}

impl View {
    /// `plain`: opened by itself, not for a folder somebody wants to see.
    pub(super) fn begin_newer(&mut self, plain: bool, cx: &mut Context<Self>) {
        if self.admin || crate::page::embedded() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let (own, may_ask) = cx.background_spawn(async { (!win::is_addon(), updates::may_be_asked()) }).await;
            let _ = this.update(cx, |v, cx| {
                v.newer.own = own;
                match v.settings.updates {
                    Some(true) => v.look_for_newer(WAIT, cx),
                    None => v.newer.asks = own && plain && may_ask,
                    _ => {}
                }
                cx.notify();
            });
        }).detach();
    }

    fn look_for_newer(&self, wait: Duration, cx: &mut Context<Self>) {
        if !self.newer.own {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            // (nobody is asked before they said yes, and not when they said no meanwhile)
            if !this.read_with(cx, |v, _| v.settings.updates == Some(true)).unwrap_or(false) {
                return;
            }
            let found = cx.background_spawn(async { updates::look() }).await;
            let _ = this.update(cx, |v, cx| {
                v.newer.found = found;
                cx.notify();
            });
        }).detach();
    }

    /// The answer to the question; `None`: not now.
    pub(super) fn answer_newer(&mut self, yes: Option<bool>, cx: &mut Context<Self>) {
        self.newer.asks = false;
        match yes {
            Some(yes) => self.tell_of_newer(yes, cx),
            None => cx.notify(),
        }
    }

    fn first_ring(&self, yes: Option<bool>, c: Hsla) -> Option<Div> {
        self.is_first_at(&Stop::Newer(yes)).then(|| self.key_frame(c))
    }

    fn tell_of_newer(&mut self, yes: bool, cx: &mut Context<Self>) {
        self.newer.asks = false;
        self.settings.updates = Some(yes);
        self.save(cx);
        if yes {
            self.look_for_newer(Duration::ZERO, cx);
        }
        cx.notify();
    }

    pub(super) fn asks_for_newer(&self) -> bool {
        self.newer.asks && self.is_first() && !matches!(self.over, Some(Over::First))
    }

    /// Before each frame: it counts once it is on the screen, not when the program only meant to ask.
    pub(super) fn count_newer(&mut self, cx: &mut Context<Self>) {
        if self.asks_for_newer() && !self.newer.counted {
            self.newer.counted = true;
            cx.background_spawn(async { updates::was_shown() }).detach();
        }
    }

    /// The question, in a window so wide (in units of the text), with the height it takes.
    pub(super) fn newer_question(&self, wide: f32, cx: &Context<Self>) -> Option<(Div, f32)> {
        if !self.asks_for_newer() {
            return None;
        }
        let l = &self.look;
        let (title, text) = (say("Should RustyTree check for new versions?"), say("Once a day it asks github.com for the number of the latest version. Nothing about you is sent, and nothing is downloaded until you ask for it."));
        let (yes, no) = (say("Yes, turn it on"), say("No"));
        let buttons = start::about_wide(yes) + start::about_wide(no) + 32. + 20. + 30. + 24.;
        let room = wide - 28. - 28. - buttons - 16.;
        let lines = (start::about_wide(text) * 12. / 13. / room.max(120.)).ceil().clamp(1., 8.);
        let high = 24. + 20. + lines * 17.;
        let d = h_flex().flex_shrink_0().w_full().h(self.px(high)).px(px(14.)).gap(px(12.)).items_center().bg(l.content).border_b_1().border_color(l.divider)
            .child(div().flex_shrink_0().child(Icon::new(I::Info).size(self.px(16.)).text_color(l.accent)))
            .child(v_flex().flex_1().min_w_0().gap(px(2.)).child(div().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().text_size(self.px(12.)).text_color(l.ink2).line_height(self.px(17.)).child(text)))
            .child(h_flex().flex_shrink_0().gap(px(8.))
                .child(self.stops_at(self.strong_button("newer-yes", yes).h(self.px(30.)).children(self.first_ring(Some(true), l.ink)), Stop::Newer(Some(true)), cx))
                .child(self.stops_at(self.button("newer-no", None, no, true).border_1().border_color(l.border).children(self.first_ring(Some(false), l.accent)), Stop::Newer(Some(false)), cx))
                .child(self.stops_at(self.button("newer-later", Some(I::X), "", true).tooltip(Self::tip(say("Not now"))).children(self.first_ring(None, l.accent)), Stop::Newer(None), cx)));
        Some((d, high))
    }

    /// In the last line, as long as there is a newer one.
    pub(super) fn newer_note(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let l = &self.look;
        let n = self.newer.found.filter(|_| self.settings.updates == Some(true))?;
        Some(self.reach(h_flex().id("newer")).flex_shrink_0().gap(px(5.)).px(px(6.)).rounded(px(5.)).hover(|s| s.bg(l.hover))
            .child(say("RustyTree {version} is available").replace("{version}", &n.to_string())).child("·").child(div().text_color(l.accent).child(say("Releases page")))
            .tooltip(Self::tip(updates::PAGE)).on_click(cx.listener(|_, _, _, cx| cx.background_spawn(async { win::open_page(updates::PAGE) }).detach())))
    }

    /// In the settings: the same answer.
    pub(super) fn newer_setting(&self, cx: &Context<Self>) -> Option<Div> {
        let (l, on) = (&self.look, self.settings.updates == Some(true));
        self.newer.own.then(|| v_flex()
            .child(self.switch_row("newer-on", say("Tell me when there is a newer version"), on).on_click(cx.listener(move |v, _, _, cx| v.tell_of_newer(!on, cx))))
            .child(div().pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Once a day it asks github.com for the number of the latest version. Nothing about you is sent, and nothing is downloaded until you ask for it."))))
    }
}
