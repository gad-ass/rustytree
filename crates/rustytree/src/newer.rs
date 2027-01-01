//! In the window: the question whether to look for newer versions, on the first screen, the word of one in the last line, and its "Update".

use super::start::Stop;
use super::*;
use crate::swap::{self, Why};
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
    /// It is being fetched, or waits for its turn.
    getting: Option<Arc<Fetch>>,
    /// It is here, but something is on its way to the bin or back.
    waits: bool,
    /// It takes this one's place now: too late for a Stop.
    changing: bool,
    /// This program does not have its own name just now.
    aside: bool,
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

    /// "Update" was pressed: fetches the newer version, puts it in this one's place, starts it and ends.
    fn update_now(&mut self, cx: &mut Context<Self>) {
        let Some(n) = self.newer.found.filter(|_| self.newer.own && !self.newer.aside && self.newer.getting.is_none() && self.why_not_back().is_none()) else { return };
        let f = Arc::new(Fetch::default());
        self.newer.getting = Some(f.clone());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn({
                let f = f.clone();
                async move { swap::prepare(n, &f) }
            }).await;
            let r = match r {
                Ok(ready) => {
                    // (what goes to the bin, or comes back, is not cut short)
                    while this.update(cx, |v, cx| {
                        let waits = v.why_not_back().is_some() && !f.is_stopped();
                        if v.newer.waits != waits {
                            v.newer.waits = waits;
                            cx.notify();
                        }
                        v.newer.changing = !waits;
                        waits
                    }).unwrap_or(false) {
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                    }
                    let Ok(folder) = this.read_with(cx, |v, _| v.root.clone()) else { return };
                    let stopped = f.is_stopped();
                    cx.background_spawn(async move { if stopped { swap::leave(ready) } else { swap::finish(ready, folder.as_deref()) } }).await
                }
                Err(e) => Err(e),
            };
            if r.is_ok() {
                // (the new window is there. What was begun here in that second is still done)
                while this.read_with(cx, |v, _| v.why_not_back().is_some()).unwrap_or(false) {
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                }
                let _ = cx.update(|cx| cx.quit());
                return;
            }
            let aside = if let Err(Why::Aside(a)) = &r { Some(a.clone()) } else { None };
            let _ = this.update(cx, |v, cx| {
                (v.newer.getting, v.newer.waits, v.newer.changing, v.newer.aside) = (None, false, false, aside.is_some());
                if let Err(why) = r && why != Why::Fetch(Bad::Stopped) {
                    v.over = Some(Over::NotUpdated(words(why)));
                }
                cx.notify();
            });
            let Some(aside) = aside else { return };
            // (what was in the way is often gone a little later, and a memory stick can be put in again)
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let a = aside.clone();
                let back = cx.background_spawn(async move { a.again() }).await;
                let goes_on = this.update(cx, |v, cx| {
                    let Some(back) = back else { return true };
                    v.newer.aside = false;
                    if back && matches!(v.over, Some(Over::NotUpdated(_))) {
                        v.over = Some(Over::NotUpdated(vec![unchanged()]));
                    }
                    cx.notify();
                    false
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }).detach();
        cx.spawn(async move |this, cx| {
            while this.update(cx, |v, cx| {
                cx.notify();
                v.newer.getting.is_some()
            }).unwrap_or(false) {
                cx.background_executor().timer(Duration::from_millis(200)).await;
            }
        }).detach();
        cx.notify();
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
    pub(super) fn newer_note(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let n = self.newer.found.filter(|_| self.settings.updates == Some(true) && !self.newer.aside)?;
        let row = h_flex().flex_shrink_0().gap(px(8.));
        let small = |id, name: &'static str| self.reach(h_flex().id(id)).h(self.px(22.)).px(px(8.)).rounded(px(5.)).border_1().border_color(l.border).bg(l.card).text_color(l.ink).child(name);
        if let Some(f) = &self.newer.getting {
            let (done, all) = f.bytes();
            let words = match () {
                _ if self.newer.waits => say("Possible again once nothing is on its way to the Recycle Bin or back.").to_string(),
                _ if f.is_checking() => say("Verifying…").into(),
                _ if all == 0 => say("Connecting…").into(),
                _ => format!("{} · {} %", say("Downloading RustyTree {v}").replace("{v}", &f.version()), done * 100 / all),
            };
            let stop = f.clone();
            return Some(row.child(words).when(all > 0 && !f.is_checking(), |d| d.child(h_flex().w(self.px(80.)).child(self.bar(done as f32 / all as f32, l.accent))))
                .when(!self.newer.changing && !f.is_stopped(), |d| d.child(small("newer-stop", say("Stop")).cursor_pointer().hover(|s| s.bg(l.hover)).on_click(cx.listener(move |_, _, _, cx| {
                    stop.stop();
                    cx.notify();
                })))));
        }
        let wait = self.why_not_back();
        let update = small("newer-update", say("Update"));
        Some(row.child(say("RustyTree {version} is available").replace("{version}", &n.to_string()))
            .child(match wait {
                Some(why) => update.text_color(l.ink3).tooltip(Self::tip(why)),
                None => update.cursor_pointer().hover(|s| s.bg(l.hover)).on_click(cx.listener(|v, _, _, cx| v.update_now(cx))),
            })
            .child(self.reach(div().id("newer")).px(px(3.)).rounded(px(5.)).text_color(l.accent).cursor_pointer().hover(|s| s.bg(l.hover)).child(say("Releases page"))
                .tooltip(Self::tip(updates::PAGE)).on_click(cx.listener(|_, _, _, cx| cx.background_spawn(async { win::open_page(updates::PAGE) }).detach()))))
    }

    /// In the settings: the same answer.
    pub(super) fn newer_setting(&self, cx: &Context<Self>) -> Option<Div> {
        let (l, on) = (&self.look, self.settings.updates == Some(true));
        self.newer.own.then(|| v_flex()
            .child(self.switch_row("newer-on", say("Tell me when there is a newer version"), on).on_click(cx.listener(move |v, _, _, cx| v.tell_of_newer(!on, cx))))
            .child(div().pb(px(4.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Once a day it asks github.com for the number of the latest version. Nothing about you is sent, and nothing is downloaded until you ask for it."))))
    }
}

fn unchanged() -> String {
    say("Nothing was changed. The new version is also on the releases page.").into()
}

/// Why there was no update, and what is there now.
fn words(why: Why) -> Vec<String> {
    let why = match why {
        Why::Aside(a) => return vec![
            say("This version of RustyTree could not get its name back. It is still there: {path}").replace("{path}", &a.path().to_string_lossy()),
            say("Rename it to “{name}”. A file that already has this name is the new version, which did not work: replace it. While this window is open, RustyTree keeps trying by itself.").replace("{name}", swap::EXE),
        ],
        Why::NoWindow => say("The new version did not show a window within a minute. This version stays open.").into(),
        Why::Named => say("Only a file named “{name}” is updated.").replace("{name}", swap::EXE),
        Why::Others => say("Another window of RustyTree is open. Close it first.").into(),
        Why::NoRight => say("Access denied").into(),
        Why::Fetch(Bad::NoServer | Bad::Refused | Bad::Stopped) => say("GitHub could not be reached. Try again later.").into(),
        Why::Fetch(Bad::Damaged(what)) => say("The archive is damaged or only partly downloaded; try downloading it again. (Detail: {what})").replace("{what}", &what),
        Why::Fetch(Bad::Other(e)) => e,
    };
    vec![why, unchanged()]
}
