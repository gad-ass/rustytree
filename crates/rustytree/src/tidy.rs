//! Over the lists of "Clean up": the field that narrows them to what somebody looks for, and the folders in which no button marks anything.

use super::*;
use crate::folders::{self, Folders, Sought, Which, Words};

impl View {
    // ---- the field over the list

    pub(super) fn new_seek_field(window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let field = cx.new(|cx| {
            let mut f = InputState::new(window, cx);
            f.set_context_menu_enabled(false);
            f
        });
        cx.subscribe_in(&field, window, |v, field, e: &InputEvent, _, cx| {
            match e {
                InputEvent::Change => {
                    let text = field.read(cx).value().to_string();
                    if v.sought != text {
                        v.sought = text;
                        v.seek_again(true, cx);
                    }
                }
                InputEvent::Focus => v.seeking = true,
                InputEvent::Blur => v.seeking = false,
                InputEvent::PressEnter { .. } => {}
            }
            cx.notify();
        }).detach();
        field
    }

    /// The field is there: the list of this tab has something in it.
    pub(super) fn has_seek_field(&self) -> bool {
        match self.tab {
            Tab::Older => self.older.done && self.older.groups() > 0,
            Tab::Copies => self.copies.found().is_some() && self.copies.groups().next().is_some(),
            _ => false,
        }
    }

    pub(super) fn go_to_seek_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.over = None;
        self.seek_field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.select_all(window, cx);
        });
        cx.notify();
    }

    /// Esc: first what stands in the field goes, then the keyboard goes back to the list. False when it is about neither.
    pub(super) fn leave_seek_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.seeking && (self.sought.is_empty() || !self.has_seek_field()) {
            return false;
        }
        if self.sought.is_empty() {
            window.focus(&self.focus, cx);
            self.seeking = false;
        } else {
            self.seek_field.update(cx, |f, cx| f.set_value("", window, cx));
            self.sought.clear();
            self.seek_again(true, cx);
        }
        cx.notify();
        true
    }

    /// Looks through both lists for what stands in the field, beside the window's thread. Until the answer is there they stay as they are.
    /// `top`: they begin with their first line again.
    pub(super) fn seek_again(&mut self, top: bool, cx: &mut Context<Self>) {
        self.seek_asked += 1;
        let (words, tree) = (Words::of(&self.sought), self.tree.clone());
        let (Some(words), Some(tree)) = (words, tree) else {
            return self.narrow(None, None, top, cx);
        };
        let (asked, number) = (self.seek_asked, self.number);
        let (older, copies) = (self.older.things(), self.copies.things());
        cx.spawn(async move |this, cx| {
            let (older, copies) = cx.background_spawn(async move { (words.find(&tree, &older), words.find(&tree, &copies)) }).await;
            let _ = this.update(cx, |v, cx| {
                // (the numbers are those of the scan that was asked)
                if v.seek_asked == asked && v.number == number {
                    v.narrow(Some(Rc::new(older)), Some(Rc::new(copies)), top, cx);
                }
            });
        }).detach();
    }

    fn narrow(&mut self, older: Option<Rc<HashSet<NodeId>>>, copies: Option<Rc<HashSet<NodeId>>>, top: bool, cx: &mut Context<Self>) {
        self.older.narrow(older);
        self.copies.narrow(copies);
        // (the lines have other places now)
        (self.anchor, self.sweep, self.over_group) = (None, None, None);
        for list in [&self.older_list, &self.copies_list].into_iter().filter(|_| top) {
            list.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn sought_now(&self) -> Option<Sought> {
        if self.tab == Tab::Older { self.older.sums(self.settings.keep_newest as usize).sought } else { self.copies.sums().sought }
    }

    /// The field, and with something in it how much of the list is there.
    pub(super) fn seek_row(&self) -> Div {
        let l = &self.look;
        let on = !self.sought.is_empty();
        let field = h_flex().flex_1().min_w(self.px(150.)).h(self.px(32.)).pl(px(8.)).gap(px(2.)).rounded(px(7.)).bg(l.hover).border_1().border_color(if self.seeking || on { l.accent } else { l.divider }).overflow_hidden()
            .child(Icon::new(I::Search).size(self.px(15.)).text_color(if on { l.accent } else { l.ink3 }))
            .child(div().flex_1().min_w_0().child(Input::new(&self.seek_field, |_, _, _, _| {}).appearance(false).clear_button(say("Clear")).px(px(4.)).text_size(self.px(13.))));
        let Some(s) = self.sought_now().filter(|_| on) else { return h_flex().child(field) };
        let count = text::part_of(&text::count(s.groups.0 as u64), &text::count(s.groups.1 as u64));
        h_flex().gap(px(10.)).child(field).child(div().flex_shrink_0().text_color(l.ink2).child(count))
    }

    /// With something in the field the two buttons that are about that alone. (Where room is dear they take the place of another row, so
    /// that nothing moves while somebody writes.)
    pub(super) fn seek_buttons(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let s = self.sought_now().filter(|_| !self.sought.is_empty() && !self.admin && self.has_seek_field())?;
        let button = |id: &'static str, name: &'static str, on: bool| self.button(id, None, name, on).border_1().border_color(if on { l.border } else { l.divider });
        let (marks, unmarks) = (s.marks && self.sees_lines(), s.unmarks);
        Some(h_flex().flex_wrap().gap(px(6.))
            .child(button("seek-mark", say("Mark what was found"), marks).when(marks, |d| d.on_click(cx.listener(|v, _, _, cx| v.mark_found(true, cx)))))
            .child(button("seek-unmark", say("Unmark what was found"), unmarks).when(unmarks, |d| d.on_click(cx.listener(|v, _, _, cx| v.mark_found(false, cx))))))
    }

    fn mark_found(&mut self, on: bool, cx: &mut Context<Self>) {
        match (self.tab == Tab::Older, on) {
            (true, true) => self.older.mark_found(self.settings.keep_newest as usize),
            (true, false) => self.older.unmark_found(),
            (false, true) => self.copies.mark_found(),
            (false, false) => self.copies.unmark_found(),
        }
        (self.older.note, self.copies.note) = (None, None);
        cx.notify();
    }

    /// Over the button that moves what is marked: it is about all of it, also what is not in the list now.
    pub(super) fn hidden_marks(&self) -> Option<Div> {
        let n = self.sought_now()?.hidden;
        (n > 0).then(|| div().pb(px(6.)).text_color(self.look.ink2).child(say("Marked but not in the list now: {n}").replace("{n}", &text::count(n))))
    }

    /// The list is empty, for nothing in it fits the words.
    pub(super) fn nothing_sought(&self) -> Option<Div> {
        self.sought_now().filter(|s| s.groups.0 == 0).map(|_| v_flex().absolute().inset_0().pt(px(28.)).items_center().text_color(self.look.ink3).child(say("Nothing in this list fits.")))
    }

    // ---- where nothing is marked

    /// What the lists have in the folders where nothing is to be marked. After every search, and when a folder comes or goes.
    pub(super) fn spare_again(&mut self) {
        let Some(t) = self.tree.clone() else { return };
        self.older.spare(folders::within(&t, &self.older.things(), &self.folders.never));
        // (of older versions those in a cloud are for somebody to look at anyway)
        let copies = self.copies.things();
        let mut spared = folders::within(&t, &copies, &self.folders.never);
        if !self.synced.is_empty() {
            spared.extend(copies.iter().map(|c| c.0).filter(|&n| self.synced.of_entry(&t, n).is_some()));
        }
        self.copies.spare(spared);
    }

    /// Reads which folders those are: another window may have changed it.
    pub(super) fn read_folders(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let now = cx.background_spawn(async { Folders::load() }).await;
            let _ = this.update(cx, |v, cx| v.take_folders(now, false, cx));
        }).detach();
    }

    fn take_folders(&mut self, now: Folders, unmark: bool, cx: &mut Context<Self>) {
        if self.folders == now {
            return;
        }
        let clouds = self.folders.synced != now.synced;
        self.folders = now;
        self.spare_again();
        if clouds {
            // (what is in them comes to the other side of the list, or back)
            self.find_older(cx);
        }
        if unmark {
            self.older.unmark_spared();
            self.copies.unmark_spared();
        }
        cx.notify();
    }

    pub(super) fn list_folder(&mut self, which: Which, folder: PathBuf, on: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { Folders::change(which, &folder, on) }).await;
            let _ = this.update(cx, |v, cx| match r {
                Ok(now) => v.take_folders(now, on, cx),
                Err(e) => {
                    v.over = Some(Over::Problem(Said::new(Tone::Error, say("Error"), e.to_string())));
                    cx.notify();
                }
            });
        }).detach();
    }

    /// Lines of a menu: for each folder that nothing is marked in it from now on, with a tick where that is so.
    pub(super) fn never_lines(&self, of: &[NodeId], cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let l = &self.look;
        let Some(tree) = self.tree.as_ref().filter(|_| !self.admin && recycle::DELETING) else { return Vec::new() };
        of.iter().enumerate().map(|(i, &n)| {
            let path = tree.path(n);
            // (one further out that is on the list is the one to take off it)
            let over = self.folders.over(&path).cloned();
            let (on, folder) = (over.is_some(), over.unwrap_or(path));
            let name = folder.file_name().map_or_else(|| folder.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()).replace(char::is_control, " ");
            self.reach(h_flex().id(("never", i))).w_full().h(self.px(32.)).px(px(10.)).gap(px(10.)).rounded(px(6.)).whitespace_nowrap().hover(|s| s.bg(l.hover))
                .child(Icon::new(if on { I::Check } else { I::ShieldCheck }).size(self.px(16.)).text_color(if on { l.accent } else { l.ink2 }))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(say("Never mark in {folder}").replace("{folder}", &name)))
                .tooltip(Self::tip(folder.to_string_lossy().replace(char::is_control, " ")))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.over = None;
                    v.list_folder(Which::Never, folder.clone(), !on, cx);
                    cx.notify();
                }))
        }).collect()
    }

    /// The folder that the menu of an entry can take off the marking: itself, and of a file in one of the two lists the one around it.
    pub(super) fn never_folder(&self, n: NodeId) -> Option<NodeId> {
        let t = self.tree.as_ref().filter(|_| !self.admin && recycle::DELETING)?;
        if t.is_dir(n) { Some(n) } else { t.parent(n).filter(|_| matches!(self.tab, Tab::Older | Tab::Copies)) }
    }

    /// The folders that the menu of a group is about: that of the versions, or those of the copies.
    pub(super) fn folders_of(&self, group: usize) -> Vec<NodeId> {
        let Some(t) = &self.tree else { return Vec::new() };
        if self.tab == Tab::Older {
            return self.older.group(group).map(|g| g.folder).into_iter().collect();
        }
        let mut all = Vec::new();
        for up in self.copies.found().and_then(|f| f.groups.get(group)).into_iter().flat_map(|g| &g.files).filter_map(|c| t.parent(c.node)) {
            if !all.contains(&up) && all.len() < 4 {
                all.push(up);
            }
        }
        all
    }

    /// Beside a file that no button marks.
    pub(super) fn spared_sign(&self, id: &'static str, at: usize) -> Stateful<Div> {
        div().id((id, at)).flex_shrink_0().child(Icon::new(I::ShieldCheck).size(self.px(14.)).text_color(self.look.ink3)).tooltip(Self::tip(say("In a folder where nothing is marked by a button")))
    }

    /// In the settings: those folders, each with a way off the list, and the same for those in a cloud.
    pub(super) fn folder_lists(&self, cx: &Context<Self>) -> Div {
        // (what is known without the user cannot be taken off)
        let known: Vec<_> = self.synced.folders.iter().filter(|s| !self.folders.synced.iter().any(|f| folders::is_same(f, &s.folder))).map(|s| (s.folder.clone(), Some(s.service.to_string()))).collect();
        let own = |f: &[PathBuf]| f.iter().map(|f| (f.clone(), None)).collect::<Vec<_>>();
        v_flex().gap(px(12.)).child(self.folder_list(Which::Never, I::ShieldCheck, say("Folders where no button marks anything"), own(&self.folders.never), cx))
            .child(self.folder_list(Which::Synced, I::Cloud, say("Folders synced with the cloud"), [known, own(&self.folders.synced)].concat(), cx))
    }

    fn folder_list(&self, which: Which, icon: I, title: &'static str, all: Vec<(PathBuf, Option<String>)>, cx: &Context<Self>) -> Div {
        let l = &self.look;
        let (at, off, add) = if which == Which::Never { ("never-at", "never-off", "never-add") } else { ("synced-at", "synced-off", "synced-add") };
        v_flex().gap(px(2.)).child(div().pb(px(4.)).child(title))
            .children(all.into_iter().enumerate().map(|(i, (f, service))| {
                let shown = f.to_string_lossy().replace(char::is_control, " ");
                h_flex().min_h(self.px(28.)).gap(px(8.)).child(Icon::new(icon).size(self.px(15.)).text_color(l.ink3))
                    .child(div().id((at, i)).flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(l.ink2).child(shown.clone()).tooltip(Self::tip(shown)))
                    .map(|d| match service {
                        Some(s) => d.child(div().flex_shrink_0().text_color(l.ink3).child(s)),
                        None => d.child(self.reach(div().id((off, i))).flex_shrink_0().p(px(4.)).rounded(px(5.)).hover(|s| s.bg(l.hover)).child(Icon::new(I::X).size(self.px(14.)).text_color(l.ink2)).tooltip(Self::tip(say("Remove from the list")))
                            .on_click(cx.listener(move |v, _, _, cx| v.list_folder(which, f.clone(), false, cx)))),
                    })
            }))
            .child(h_flex().child(self.button(add, Some(I::Plus), say("Choose a folder…"), true).border_1().border_color(l.border).on_click(cx.listener(move |_, _, _, cx| {
                let picked = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(p))) = picked.await && let Some(p) = p.into_iter().next() {
                        let _ = this.update(cx, |v, cx| v.list_folder(which, p, true, cx));
                    }
                }).detach();
            }))))
    }
}
