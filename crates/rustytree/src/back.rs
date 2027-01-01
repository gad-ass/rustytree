//! Back from the Recycle Bin, as the window shows it: what went last is offered beside the bin's button, all that went earlier in the bin's
//! panel, and where a place is taken there is one question for all of them.

use super::*;
use crate::putback::{self, Back, Binned, Came, Lot, Of, Why};

/// So long it is said what came back.
const SAID: Duration = Duration::from_secs(10);

/// What a list has come to so far.
#[derive(Clone, Default)]
pub(super) struct So {
    back: u64,
    left: Vec<(Binned, Why)>,
}

/// Things whose places are taken by something else now.
pub(super) struct Taken {
    file: PathBuf,
    items: Vec<Binned>,
    rows: Arc<Vec<ask::Row>>,
    so: So,
}

#[derive(Default)]
pub(super) struct Returns {
    /// What is still in the bin of what RustyTree moved there, as it was looked at last.
    lots: Vec<Lot>,
    asked: u64,
    /// How many lists are written down, and how much they take.
    pub held: (u64, u64),
    /// The one that this window moved last: it is offered in the strip.
    last: Option<PathBuf>,
    /// On its way back.
    on: Option<Arc<Back>>,
    /// How many came back a moment ago, and which time that was.
    came: Option<u64>,
    times: u64,
    /// What is to be said of it, once nothing else is asked.
    later: Option<Over>,
}

fn clean(s: &std::ffi::OsStr) -> String {
    s.to_string_lossy().replace(char::is_control, " ")
}

fn row_of_binned(b: &Binned, under: String) -> ask::Row {
    let name = b.from.file_name().unwrap_or_default();
    let icon = if b.dir { I::Folder } else { kind_icon(Kind::of(name.to_string_lossy().as_bytes())) };
    ask::Row { icon, name: clean(name).into(), note: text::size(b.size).into(), under: under.into(), node: None }
}

/// The scans that know of what went, each once, to take it back into their numbers.
type Trees = Vec<Arc<Tree>>;

impl View {
    /// Something is on its way back.
    pub(super) fn is_putting_back(&self) -> bool {
        self.returns.on.is_some()
    }

    /// Why nothing can be put back now, in words.
    pub(super) fn why_not_back(&self) -> Option<&'static str> {
        (self.is_moving() || self.is_putting_back() || self.emptying).then(|| say("Possible again once nothing is on its way to the Recycle Bin or back."))
    }

    fn may_put_back(&self) -> bool {
        recycle::DELETING && !self.admin && self.why_not_back().is_none()
    }

    /// Looks what of it is still in the bin.
    pub(super) fn look_at_lots(&mut self, cx: &mut Context<Self>) {
        if self.admin || !recycle::DELETING {
            return;
        }
        self.returns.asked += 1;
        let asked = self.returns.asked;
        cx.spawn(async move |this, cx| {
            let (lots, held) = cx.background_spawn(async { putback::folder().map(|d| (putback::lots(&d), putback::held(&d))).unwrap_or_default() }).await;
            let _ = this.update(cx, |v, cx| if v.returns.asked == asked && (&v.returns.lots, v.returns.held) != (&lots, held) {
                (v.returns.lots, v.returns.held) = (lots, held);
                cx.notify();
            });
        }).detach();
    }

    /// The bin may have been emptied elsewhere: what is offered is looked at again.
    pub(super) fn look_at_lots_again(&mut self, cx: &mut Context<Self>) {
        if !self.returns.lots.is_empty() {
            self.look_at_lots(cx);
        }
    }

    /// A list went to the bin: `file` says what of it, where that could be written down.
    pub(super) fn went_to_bin(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        (self.returns.last, self.returns.came) = (file, None);
        self.look_at_lots(cx);
    }

    /// Puts a list back.
    fn put_back_lot(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        if self.may_put_back() {
            self.bring_back(file, None, So::default(), cx);
        }
    }

    /// `under_other_names`: only these, whose places are taken.
    fn bring_back(&mut self, file: PathBuf, under_other_names: Option<Vec<Binned>>, so: So, cx: &mut Context<Self>) {
        let on = Arc::new(Back::default());
        // (the bin's panel stays: the second click of a double one would mean what lies under it)
        (self.returns.on, self.returns.came) = (Some(on.clone()), None);
        // (a scan from before would not have what comes)
        self.age.send();
        let busy = recycle::Busy::new();
        let trees: Trees = self.trees();
        cx.spawn(async move |this, cx| {
            // (under another name it is something new for every scan: then it is found as whatever else comes)
            let known = under_other_names.is_none();
            let (f, t) = (file.clone(), trees.clone());
            let (things, there) = cx.background_spawn(async move {
                let things = if known { putback::things(&f) } else { Vec::new() };
                let wanted: Vec<_> = things.iter().map(|b| (b.from.as_path(), b.id())).collect();
                let there: Vec<_> = t.iter().map(|t| t.find_forgotten(&wanted)).collect();
                (things, there)
            }).await;
            let brought: Vec<PathBuf> = things.iter().enumerate().filter(|(i, _)| there.iter().any(|t| t[*i].is_some())).map(|(_, b)| b.from.clone()).collect();
            let told = this.update(cx, |v, _| v.watches().for_each(|w| w.brings(&brought)));
            if told.is_err() {
                return;
            }
            let (f, only) = (file.clone(), under_other_names.map(|l| l.iter().map(Binned::key).collect::<HashSet<_>>()));
            let came = cx.background_spawn(async move {
                let _busy = busy;
                putback::put_back(&f, only.as_ref(), !known, &on)
            }).await;
            let _ = this.update(cx, |v, cx| v.came_back(file, things, trees.into_iter().zip(there).collect(), came, so, cx));
        }).detach();
        cx.notify();
    }

    fn trees(&self) -> Trees {
        let mut all: Trees = Vec::new();
        let ended = self.away.iter().flat_map(|a| a.trees()).chain(self.late.iter().map(|j| &j.tree));
        for t in self.tree.iter().chain(ended) {
            if !all.iter().any(|a| Arc::ptr_eq(a, t)) {
                all.push(t.clone());
            }
        }
        all
    }

    fn watches(&self) -> impl Iterator<Item = &Watch> {
        self.watch.iter().chain(self.away.iter().filter_map(|a| a.watch()))
    }

    /// They are there: each scan that had them has them again, with their sizes, and what could not come is said.
    fn came_back(&mut self, file: PathBuf, things: Vec<Binned>, there: Vec<(Arc<Tree>, Vec<Option<NodeId>>)>, came: Came, mut so: So, cx: &mut Context<Self>) {
        let back: HashSet<PathBuf> = came.back.iter().filter(|(b, to)| b.from == *to).map(|(b, _)| b.key()).collect();
        let (is_back, not): (Vec<_>, Vec<_>) = things.iter().enumerate().partition(|(_, b)| back.contains(&b.key()));
        let not: Vec<PathBuf> = not.into_iter().map(|(_, b)| b.from.clone()).collect();
        self.watches().for_each(|w| w.did_not_bring(&not));
        let mut single = None;
        for (t, nodes) in &there {
            let wanted: Vec<NodeId> = is_back.iter().filter_map(|(i, _)| nodes[*i]).collect();
            let got: HashSet<NodeId> = t.take_back(&wanted).into_iter().collect();
            // (what a scan cannot take back, such as something in a folder that is not there for it, it does not know of: that is a change)
            let lost: Vec<&Path> = is_back.iter().filter(|(i, _)| nodes[*i].is_none_or(|n| !got.contains(&n))).map(|(_, b)| b.from.as_path()).collect();
            if self.tree.as_ref().is_some_and(|s| Arc::ptr_eq(s, t)) {
                if let (Some(first), Some(root)) = (lost.iter().find(|p| self.root.as_ref().is_some_and(|r| p.starts_with(r))), &self.root) {
                    if let Some(w) = &self.watch { w.tell(first) } else if self.scan.is_none() { (self.stale, self.stale_by) = (true, Some(root.join(first))) }
                }
                if !got.is_empty() {
                    single = (got.len() == 1 && things.len() == 1).then(|| got.iter().next().copied()).flatten();
                    self.grown(cx);
                }
            }
            self.away.iter_mut().filter(|a| a.is_of(t)).for_each(|a| a.has_more(lost.first().copied()));
        }
        if let Some(n) = single.filter(|_| matches!(self.over, None | Some(Over::Bin))) {
            self.reveal(n, true, cx);
        }
        self.returns.on = None;
        so.back += came.back.len() as u64;
        so.left.extend(came.left);
        if came.taken.is_empty() {
            self.say_back(so, cx);
        } else {
            let rows = came.taken.iter().map(|b| row_of_binned(b, clean(b.from.parent().unwrap_or(Path::new("")).as_os_str()))).collect();
            self.returns.later = Some(Over::Taken(Rc::new(Taken { file, items: came.taken, rows: Arc::new(rows), so })));
        }
        self.look_at_lots(cx);
        self.read_bins(cx);
        self.start_next(cx);
        cx.notify();
    }

    /// The scan shown has more in it than a moment ago.
    fn grown(&mut self, cx: &mut Context<Self>) {
        self.copies_again(cx);
        self.find_older(cx);
        self.ask(cx);
    }

    /// The duplicates are looked for anew where they were; what was read of a file already is not read again, and the marks stay.
    pub(super) fn copies_again(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none() && !matches!(self.copies.state, copies::State::Before)) else { return };
        let waits = matches!(self.copies.state, copies::State::Searching(..));
        self.copies.search(tree, self.copies.folder_or(self.view, false), (self.settings.copies_from as u64) << 20, false);
        if !waits {
            self.follow_search(cx);
        }
    }

    /// What is asked or said next, as soon as nothing else lies over the window. (A panel that only shows something makes room.)
    pub(super) fn ask_later(&mut self) {
        if matches!(self.over, None | Some(Over::Bin)) && let Some(o) = self.returns.later.take() {
            self.over = Some(o);
        }
    }

    fn say_back(&mut self, so: So, cx: &mut Context<Self>) {
        if !so.left.is_empty() {
            let head = say("Put back: {n}. Not put back: {m}.").replace("{n}", &text::count(so.back)).replace("{m}", &text::count(so.left.len() as u64));
            let rows = so.left.iter().map(|(b, why)| row_of_binned(b, why.said())).collect();
            self.returns.later = Some(Over::Problem(Said::of_each(Tone::Warning, &head, rows)));
        }
        if so.back > 0 {
            (self.returns.came, self.returns.times) = (Some(so.back), self.returns.times + 1);
            let time = self.returns.times;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAID).await;
                let _ = this.update(cx, |v, cx| if v.returns.times == time {
                    v.returns.came = None;
                    cx.notify();
                });
            }).detach();
        }
        cx.notify();
    }

    /// The question about the places that are taken: those things come back beside what lies there, or stay in the bin.
    pub(super) fn taken_card(&self, t: &Taken) -> Card {
        let what = say("Something with the same name is there now. Nothing is replaced: these stay in the Recycle Bin, or come back under another name.");
        Card { text: vec![what.into()], list: Some(List::of(t.rows.clone())), main: Some((say("Put back as “name (2)”"), false)), ..Card::new(Tone::Bin, say("Places already taken: {n}").replace("{n}", &text::count(t.items.len() as u64)), say("Skip")) }
    }

    pub(super) fn answer_taken(&mut self, t: &Taken, rename: bool, cx: &mut Context<Self>) {
        self.over = None;
        if rename && self.may_put_back() {
            self.bring_back(t.file.clone(), Some(t.items.clone()), t.so.clone(), cx);
        } else {
            self.say_back(t.so.clone(), cx);
        }
    }

    // ---- how it looks

    /// What a list is about, in a few words.
    fn lot_name(lot: &Lot) -> String {
        match (&lot.single, lot.of) {
            (Some((p, _)), _) => clean(p.file_name().unwrap_or(p.as_os_str())),
            (_, Of::Older) => say("{n} older versions").replace("{n}", &text::count(lot.items)),
            (_, Of::Copies) => say("{n} duplicates").replace("{n}", &text::count(lot.items)),
            _ => Self::how_many(lot),
        }
    }

    fn how_many(lot: &Lot) -> String {
        if lot.folders { text::items(lot.items) } else { text::files(lot.items) }
    }

    /// Beside the bin's button: what went last and the way back, until something else goes.
    pub(super) fn back_note(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let roomy = self.wide / l.text >= 1000.;
        let row = || h_flex().flex_shrink_0().gap(px(8.)).whitespace_nowrap().text_color(l.ink2);
        let words = |s: String| div().max_w(self.px(300.)).overflow_hidden().text_ellipsis().child(s);
        if let Some(on) = &self.returns.on {
            let (done, all) = (on.done.load(std::sync::atomic::Ordering::Relaxed), on.all.load(std::sync::atomic::Ordering::Relaxed));
            let s = say("Putting back…").to_string();
            return Some(row().child(words(if all > 1 { format!("{s} {}", text::part_of(&text::count(done), &text::count(all))) } else { s })));
        }
        if let Some(n) = self.returns.came {
            return Some(row().child(Icon::new(I::CircleCheck).size(self.px(16.)).text_color(l.accent)).child(words(say("Put back: {n}").replace("{n}", &text::count(n)))));
        }
        let lot = self.returns.last.as_ref().and_then(|f| self.returns.lots.iter().find(|l| l.file == *f)).filter(|l| !l.away)?;
        let said = if lot.single.is_some() { say("“{name}” is in the Recycle Bin").replace("{name}", &Self::lot_name(lot)) } else { say("{items} in the Recycle Bin").replace("{items}", &Self::how_many(lot)) };
        let tip = self.why_not_back().map_or_else(|| said.clone(), String::from);
        let (can, file) = (self.may_put_back(), lot.file.clone());
        Some(row().when(roomy, |d| d.child(words(said)))
            .child(self.button("lot-back", Some(I::Undo2), say("Put back"), can).border_1().border_color(if can { l.border } else { l.divider }).tooltip(Self::tip(tip))
                // (the second click of a double one finds the button off)
                .on_click(cx.listener(move |v, _, _, cx| v.put_back_lot(file.clone(), cx)))))
    }

    /// In the bin's panel: what RustyTree moved there, the last first.
    pub(super) fn lot_rows(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        if self.returns.lots.is_empty() || self.admin {
            return None;
        }
        let can = self.may_put_back();
        self.keys.scrolls(&self.keys.panel_at);
        let rows = self.returns.lots.iter().enumerate().map(|(i, lot)| {
            let (icon, place) = match &lot.single {
                Some((p, true)) => (I::Folder, p.parent()),
                Some((p, false)) => (kind_icon(Kind::of(p.file_name().unwrap_or_default().to_string_lossy().as_bytes())), p.parent()),
                None => (I::Files, Some(lot.root.as_path())),
            };
            let place = clean(place.unwrap_or(Path::new("")).as_os_str());
            let (on, file) = (can && !lot.away, lot.file.clone());
            let ink = if lot.away { l.ink3 } else { l.ink };
            let under = if lot.away { say("This drive is not connected.").to_string() } else { format!("{} · {place}", text::day_or_time(lot.at)) };
            let why = if lot.away { Some(say("This drive is not connected.")) } else { self.why_not_back() };
            h_flex().id(("lot", i)).w_full().flex_shrink_0().px(px(10.)).py(px(5.)).gap(px(10.)).rounded(px(6.)).hover(|s| s.bg(l.hover))
                .child(Icon::new(icon).size(self.px(16.)).text_color(if lot.away { l.ink3 } else if icon == I::Folder { folder_ink(l) } else { l.ink2 }))
                .child(v_flex().flex_1().min_w_0()
                    .child(h_flex().gap(px(6.)).text_color(ink).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(Self::lot_name(lot))).child(div().flex_shrink_0().text_color(l.ink3).child(format!("· {}", text::size(lot.size)))))
                    .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(l.ink3).text_size(self.px(12.)).child(under)))
                .child(self.small_button(("lot-row", i as u64), Some(I::Undo2), say("Put back").into()).when(!on, |d| d.opacity(0.5)).when_some(why, |d, why| d.tooltip(Self::tip(why)))
                    .on_click(cx.listener(move |v, _, _, cx| if on { v.put_back_lot(file.clone(), cx) })))
        });
        Some(v_flex().child(div().my(px(4.)).h(px(1.)).bg(l.divider))
            .child(div().px(px(10.)).pt(px(4.)).pb(px(2.)).text_color(l.ink3).text_size(self.px(12.)).child(say("Moved by RustyTree")))
            .child(v_flex().id("lot-rows").max_h(self.px(290.)).overflow_y_scroll().track_scroll(&self.keys.panel_at).children(rows)))
    }
}
