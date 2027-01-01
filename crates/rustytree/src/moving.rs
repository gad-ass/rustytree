//! What is on its way to the Recycle Bin, seen from every place of the window: the lists that wait and the one that goes, the way back to
//! where one was chosen, what came of it, and what happens when the window is closed meanwhile.

use super::*;
use crate::queue::{Done, Job, Lock, What};

/// How high a line over the views is.
pub(super) const LINE: f32 = 38.;

/// So many results stay until somebody has seen them; an older one goes.
const RESULTS: usize = 3;

/// So long one stays that nobody has to do anything about.
const SAID: Duration = Duration::from_secs(10);

/// A scan that is not shown, with all that was chosen in it: whoever comes back finds it as it was, without another scan.
pub(super) struct Away {
    root: PathBuf,
    tree: Arc<Tree>,
    outcome: Option<Result<Outcome, String>>,
    model: Rc<Model>,
    model_area: (f32, f32),
    model_view: NodeId,
    watch: Option<Watch>,
    changes: (u64, u64),
    stale: bool,
    stale_by: Option<PathBuf>,
    view: NodeId,
    history: Vec<Place>,
    loose: Option<(Loose, u32)>,
    open: HashSet<NodeId>,
    open_files: HashSet<NodeId>,
    earlier: Vec<Kept>,
    compare: Option<Arc<Compare>>,
    chosen_earlier: Option<u64>,
    by_change: Option<bool>,
    numbered: Arc<std::sync::Mutex<Numbered>>,
    selected: Option<NodeId>,
    in_list: bool,
    on_head: bool,
    alone: bool,
    tab: Tab,
    wanted: String,
    basket: Basket,
    copies: Copies,
    older: Older,
    synced: Rc<Here>,
    lists: [UniformListScrollHandle; 5],
    /// Lists that ended meanwhile, chosen in it or with things of it in them: what went leaves it, and what did not is marked again.
    ended: Vec<Arc<Job>>,
    /// Something came back into it meanwhile.
    grew: bool,
}

impl Away {
    pub(super) fn is_of(&self, tree: &Arc<Tree>) -> bool {
        Arc::ptr_eq(&self.tree, tree)
    }

    /// Its own, and those of the lists that ended meanwhile.
    pub(super) fn trees(&self) -> impl Iterator<Item = &Arc<Tree>> {
        std::iter::once(&self.tree).chain(self.ended.iter().map(|j| &j.tree))
    }

    pub(super) fn watch(&self) -> Option<&Watch> {
        self.watch.as_ref()
    }

    /// Things came back into it; `lost`: one of those that this scan knows nothing of.
    pub(super) fn has_more(&mut self, lost: Option<&Path>) {
        self.grew = true;
        if let Some(p) = lost.filter(|p| p.starts_with(&self.root)) {
            if let Some(w) = &self.watch { w.tell(p) } else { (self.stale, self.stale_by) = (true, Some(p.into())) }
        }
    }
}

/// The entries of `job` that did not go, as the scan `t` numbers them: by itself where it is of that scan, else only by what was found of
/// it there.
fn left_of(job: &Job, t: &Arc<Tree>, found: Option<&HashMap<NodeId, NodeId>>) -> HashSet<NodeId> {
    let left = job.items.iter().map(|i| i.node).filter(|&n| !job.tree.is_gone(n));
    if job.is_of(t) { left.collect() } else { left.filter_map(|n| found?.get(&n).copied()).collect() }
}

impl View {
    // ---- the queue

    /// Something goes to the bin or waits for it.
    pub(super) fn is_moving(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The one that goes takes things out of the scan shown.
    pub(super) fn moves_here(&self) -> bool {
        self.jobs.first().is_some_and(|j| self.tree.as_ref().is_some_and(|t| j.is_of(t)) || self.found_here.get(&j.id).is_some_and(|m| !m.is_empty()))
    }

    /// What was said yes to before: it needs its room in the bin as well.
    pub(super) fn before(&self) -> impl FnOnce() -> Vec<(PathBuf, u64)> + Send + 'static {
        let jobs = self.jobs.clone();
        move || jobs.iter().flat_map(|j| j.rooms()).collect()
    }

    /// Puts at the end of the queue what a question was about. It goes at once when nothing is before it.
    pub(super) fn send_off(&mut self, what: What, cx: &mut Context<Self>) {
        let (Some(tree), Some(root)) = (self.tree.clone().filter(|_| self.may_delete()), self.root.clone()) else { return };
        let of_basket = matches!(self.over, Some(Over::DeleteBasket(_)));
        self.job_id += 1;
        let mut job = Job::new(self.job_id, tree, root, self.tab, what, Vec::new());
        if of_basket {
            let nodes: HashSet<NodeId> = job.items.iter().map(|i| i.node).collect();
            // (what was left out of the question stays collected)
            let (goes, stays) = std::mem::take(&mut self.basket.items).into_iter().partition(|i| i.files.iter().all(|f| nodes.contains(&f.0)));
            (job.basket, self.basket.items) = (goes, stays);
        }
        self.over = None;
        self.jobs.push(Arc::new(job));
        self.relock();
        self.start_next(cx);
        cx.notify();
    }

    /// The first one that waits begins, when none goes.
    pub(super) fn start_next(&mut self, cx: &mut Context<Self>) {
        if self.runs || self.is_putting_back() {
            return;
        }
        let Some(job) = self.jobs.first().cloned() else { return };
        self.runs = true;
        self.age.send();
        for i in &job.items {
            self.watch.iter().chain(self.away.iter().filter_map(|a| a.watch.as_ref())).for_each(|w| w.is_own(&i.path));
        }
        let (busy, preview, mine) = (recycle::Busy::new(), self.preview.let_go(), job.clone());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move {
                let _busy = busy;
                preview.wait();
                mine.run()
            }).await;
            let _ = this.update(cx, |v, cx| v.job_ended(&job, r.unwrap_or_default(), cx));
        }).detach();
        self.follow_job(cx);
    }

    /// While something goes: the window says how far it is, and what is there leaves it.
    fn follow_job(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.first().cloned() else { return };
        cx.spawn(async move |this, cx| {
            let mut last = std::time::Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_millis(160)).await;
                let on = this.update(cx, |v, cx| {
                    let on = v.jobs.first().is_some_and(|j| j.id == job.id);
                    // (a large scan takes a while to be worked out anew: that is not more than a quarter of the time)
                    if on && !v.asking && last.elapsed() > (v.answer_took * 4).max(Duration::from_millis(450)) {
                        v.went(&job, &job.moving.take_gone(), cx);
                        last = std::time::Instant::now();
                    }
                    // (the places that became empty are closed also when nothing else goes for a while, and at the end)
                    if v.map_waits && (!on || !v.asking && v.map_since.elapsed() >= MAP_RESTS) {
                        v.ask(cx);
                    }
                    cx.notify();
                    on
                });
                if !on.unwrap_or(false) {
                    return;
                }
            }
        }).detach();
    }

    /// These of a list are in the bin: they leave the list's own scan, and the one shown where they are in it too.
    fn went(&mut self, job: &Job, gone: &[NodeId], cx: &mut Context<Self>) {
        let Some(t) = self.tree.clone().filter(|_| !gone.is_empty()) else { return gone.iter().for_each(|&n| job.tree.forget(n)) };
        if job.is_of(&t) {
            return self.take_away(&t, gone, cx);
        }
        gone.iter().for_each(|&n| job.tree.forget(n));
        let here: Vec<NodeId> = self.found_here.get(&job.id).map(|m| gone.iter().filter_map(|n| m.get(n).copied()).collect()).unwrap_or_default();
        self.take_away(&t, &here, cx);
    }

    /// They are there, or stopped: what stayed is free again and said, and the next one begins.
    fn job_ended(&mut self, job: &Arc<Job>, r: copies::Moved, cx: &mut Context<Self>) {
        // (the frames of a sequence that stopped halfway are told only here)
        let rest: Vec<NodeId> = job.moving.take_gone().into_iter().chain(r.gone.iter().copied()).filter(|&n| !job.tree.is_gone(n)).collect();
        let single = job.moving.name.is_some().then(|| job.items[0].node);
        let here = self.tree.as_ref().is_some_and(|t| job.is_of(t));
        // (it may have been listed in the scan shown, by other numbers)
        let touched = here || self.found_here.get(&job.id).is_some_and(|m| !m.is_empty());
        let is_there = |n: NodeId| !job.tree.is_gone(n) && !rest.contains(&n);
        let above = single.filter(|&n| here && !is_there(n) && self.selected.is_none_or(|s| self.within(s, n))).and_then(|n| job.tree.parent(n));
        self.went(job, &rest, cx);
        if above.is_some() {
            self.selected = above.filter(|&p| p != self.view);
        }
        let left: Vec<PathBuf> = job.items.iter().filter(|i| !job.tree.is_gone(i.node)).map(|i| i.path.clone()).collect();
        self.watch.iter().chain(self.away.iter().filter_map(|a| a.watch.as_ref())).for_each(|w| w.are_not_own(&left));
        self.runs = false;
        self.jobs.retain(|j| j.id != job.id);
        self.let_back(job);
        self.read_bins(cx);
        if touched {
            self.find_older(cx);
        }
        let noted = job.moving.lot.as_ref().and_then(|l| l.end());
        let is_noted = noted.is_some();
        if !r.gone.is_empty() || is_noted {
            self.went_to_bin(noted, cx);
        }
        self.say_done(job, r, here, is_noted, cx);
        self.start_next(cx);
        self.ask(cx);
        cx.notify();
    }

    /// What of a list did not go is as free as before, and marked or collected as it was.
    fn let_back(&mut self, job: &Arc<Job>) {
        let found = self.found_here.remove(&job.id);
        self.relock();
        if let Some(t) = self.tree.clone() {
            put_back(job, &t, found.as_ref(), &mut self.older, &mut self.copies, &mut self.basket);
        }
        self.away.iter_mut().for_each(|a| a.ended.push(job.clone()));
        // (the scan that runs may have seen what went since)
        if self.scan.is_some() {
            self.late.push(job.clone());
        }
    }

    fn say_done(&mut self, job: &Job, r: copies::Moved, here: bool, noted: bool, cx: &mut Context<Self>) {
        let single = job.moving.name.is_some();
        // (what was not begun after a "stop" is no failure: it is only counted)
        let (gone, left) = (r.gone.len() as u64, (job.items.len() - r.gone.len().min(job.items.len())) as u64);
        // (where another question is open, that one is not taken away)
        let free = here && self.over.is_none();
        if here && self.tab == Tab::Copies && matches!(job.what, What::Copies(_)) {
            self.copies.moved |= gone > 0;
            // (with nothing left to list the heading says it)
            if gone > 0 && !self.copies.lines.is_empty() {
                self.copies.note = Some(format!("{} {} · {}", say("The copies were moved to the Recycle Bin."), text::files(gone), text::size(r.freed)));
            }
        }
        if single {
            match r.left.into_iter().next() {
                // (one thing at a time, on the screen it was sent from: it left before the user's eyes)
                None if here || gone == 0 => return,
                None => self.add_done(job, gone, r.freed, 0, None),
                Some((n, No::Grown(now))) if free => self.over = Some(Over::Delete(n, Rc::new(*now), true)),
                Some((n, no)) => {
                    let said = no.said(Some(ask::Row { node: None, note: text::size(job.moving.size).into(), ..plain_row(&job.tree, n) }), "");
                    if free { self.over = Some(Over::Problem(said)) } else { self.add_done(job, gone, r.freed, left.max(1), Some(said)) }
                }
            }
            return cx.notify();
        }
        let head = say("Moved: {n}. Not moved: {m}.").replace("{n}", &text::count(gone)).replace("{m}", &text::count(r.left.len() as u64));
        let said = (!r.left.is_empty()).then(|| {
            // (their numbers mean nothing in another scan: the rows only say what they are)
            let rows: Vec<_> = r.left.iter().map(|(n, no)| ask::Row { under: no.why().into(), node: None, ..plain_row(&job.tree, *n) }).collect();
            Said::of_each(Tone::Warning, &head, rows)
        });
        if let Some(said) = said.clone().filter(|_| free) {
            self.over = Some(Over::Problem(said));
        }
        let id = job.id;
        // (all went before the user's eyes: said, and nobody has to close it)
        if here && left == 0 && said.is_none() {
            // (the strip says it, with the way back)
            if noted {
                return cx.notify();
            }
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAID).await;
                let _ = this.update(cx, |v, cx| {
                    v.done.retain(|d| d.id != id);
                    v.forget_away(cx);
                    cx.notify();
                });
            }).detach();
        }
        self.add_done(job, gone, r.freed, left, said);
        cx.notify();
    }

    fn add_done(&mut self, job: &Job, gone: u64, freed: u64, left: u64, said: Option<Said>) {
        if self.done.len() == RESULTS {
            self.done.remove(0);
        }
        self.done.push(Done { id: job.id, root: job.root.clone(), tab: job.tab, gone, freed, left, said });
    }

    /// Takes one out of the queue; the one that goes stops after the file it is at.
    fn drop_job(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(i) = self.jobs.iter().position(|j| j.id == id) else { return };
        self.jobs[i].moving.stop();
        if i > 0 || !self.runs {
            let job = self.jobs.remove(i);
            self.let_back(&job);
            self.ask(cx);
        }
        if self.jobs.len() < 2 && matches!(self.over, Some(Over::Queue)) {
            self.over = None;
        }
        cx.notify();
    }

    /// The one that goes stops, and what waits does not begin.
    fn stop_all(&mut self, cx: &mut Context<Self>) {
        for id in self.jobs.iter().skip(1).map(|j| j.id).collect::<Vec<_>>() {
            self.drop_job(id, cx);
        }
        self.jobs.iter().for_each(|j| j.moving.stop());
        cx.notify();
    }

    // ---- the entries of one scan in another

    /// What is on its way has no mark in the scan shown and gets none.
    pub(super) fn relock(&mut self) {
        let lock = self.tree.clone().map(|t| {
            let mut nodes = HashSet::new();
            for j in &self.jobs {
                nodes.extend(left_of(j, &t, self.found_here.get(&j.id)).into_iter().filter(|&n| !t.is_gone(n)));
            }
            Lock::of(t, nodes)
        });
        self.lock = Rc::new(lock.unwrap_or_default());
        self.older.lock(self.lock.clone());
        self.copies.lock(self.lock.clone());
        let lock = self.lock.clone();
        self.basket.keep(|n| !lock.goes(n));
    }

    /// Lists chosen in other scans can have things of the one shown: they are looked for by path and id, beside the window's thread.
    /// `ended`: some that did so while nobody could look.
    pub(super) fn look_for_moving(&mut self, ended: Vec<Arc<Job>>, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone().filter(|_| self.scan.is_none()) else { return };
        let now = self.jobs.iter().filter(|j| !self.found_here.contains_key(&j.id)).cloned();
        for job in now.chain(ended).filter(|j| !j.is_of(&tree)).collect::<Vec<_>>() {
            let tree = tree.clone();
            cx.spawn(async move |this, cx| {
                let (t, j) = (tree.clone(), job.clone());
                let found = cx.background_spawn(async move { j.find_in(&t) }).await;
                let _ = this.update(cx, |v, cx| {
                    // (another scan came meanwhile, where these numbers are other things)
                    if !v.tree.as_ref().is_some_and(|t| Arc::ptr_eq(t, &tree)) {
                        return;
                    }
                    // (what went while this scan ran, or since)
                    let gone: Vec<NodeId> = found.iter().filter(|(old, new)| job.tree.is_gone(**old) && !tree.is_gone(**new)).map(|(_, &new)| new).collect();
                    if v.jobs.iter().any(|j| j.id == job.id) {
                        v.found_here.insert(job.id, found);
                        v.relock();
                    } else {
                        put_back(&job, &tree, Some(&found), &mut v.older, &mut v.copies, &mut v.basket);
                    }
                    v.take_away(&tree, &gone, cx);
                    cx.notify();
                });
            }).detach();
        }
    }

    // ---- leaving a scan and coming back

    /// Whether somebody may want to go back to this one: something of it goes or waits, or what came of it was not seen yet.
    fn is_wanted(&self, root: &Path, tree: &Arc<Tree>) -> bool {
        self.jobs.iter().any(|j| j.is_of(tree) || j.root == root) || self.done.iter().any(|d| d.root == root) || self.visit.as_deref() == Some(root)
    }

    /// The scan shown makes room for another one. It is kept when somebody may want to go back to it; one that still runs is not.
    pub(super) fn put_away(&mut self) {
        let (Some(root), Some(tree)) = (self.root.clone(), self.tree.clone()) else { return };
        if self.scan.is_some() || !matches!(self.outcome, Some(Ok(_))) || !self.is_wanted(&root, &tree) {
            return;
        }
        let new = UniformListScrollHandle::new;
        self.away.retain(|a| a.root != root);
        self.away.push(Away {
            root, tree, outcome: self.outcome.take(), model: self.model.clone(), model_area: self.model_area, model_view: self.model_view,
            watch: self.watch.take(), changes: self.changes, stale: self.stale, stale_by: self.stale_by.take(),
            view: self.view, history: std::mem::take(&mut self.history), loose: self.loose, open: std::mem::take(&mut self.open), open_files: std::mem::take(&mut self.open_files),
            earlier: std::mem::take(&mut self.earlier), compare: self.compare.take(), chosen_earlier: self.chosen_earlier, by_change: self.by_change, numbered: self.numbered.clone(),
            selected: self.selected, in_list: self.in_list, on_head: self.on_head, alone: self.alone, tab: self.tab, wanted: self.wanted.clone(),
            basket: std::mem::take(&mut self.basket), copies: std::mem::take(&mut self.copies), older: std::mem::take(&mut self.older), synced: std::mem::take(&mut self.synced),
            lists: [std::mem::replace(&mut self.rows, new()), std::mem::replace(&mut self.list, new()), std::mem::replace(&mut self.copies_list, new()), std::mem::replace(&mut self.older_list, new()), std::mem::replace(&mut self.changes_list, new())],
            ended: Vec::new(), grew: false,
        });
    }

    /// Those that nobody will ask for any more. (A large tree is given back beside the window's thread.)
    pub(super) fn forget_away(&mut self, cx: &mut Context<Self>) {
        let (stay, go): (Vec<_>, Vec<_>) = std::mem::take(&mut self.away).into_iter().partition(|a| self.is_wanted(&a.root, &a.tree));
        self.away = stay;
        for a in go {
            let (tree, compare) = (a.tree.clone(), a.compare.clone());
            drop(a);
            cx.background_spawn(async move { drop((tree, compare)) }).detach();
        }
    }

    /// Shows a scan that was kept. False when there is none of that folder.
    pub(super) fn come_back(&mut self, root: &Path, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.away.iter().position(|a| a.root == root) else { return false };
        let a = self.away.remove(i);
        self.put_away();
        (self.root, self.tree, self.outcome) = (Some(a.root), Some(a.tree.clone()), a.outcome);
        // (what was asked for it before it was put away is not waited for: it is asked for again)
        self.number += 1;
        if self.visit == self.root {
            self.visit = None;
        }
        (self.model, self.model_area, self.model_view, self.flow) = (a.model, a.model_area, a.model_view, None);
        (self.watch, self.changes, self.stale, self.stale_by) = (a.watch, a.changes, a.stale, a.stale_by);
        (self.waits, self.refreshing, self.scan, self.reading) = (None, false, None, None);
        (self.view, self.history, self.loose, self.open, self.open_files) = (a.view, a.history, a.loose, a.open, a.open_files);
        (self.earlier, self.compare, self.chosen_earlier, self.by_change, self.numbered) = (a.earlier, a.compare, a.chosen_earlier, a.by_change, a.numbered);
        (self.selected, self.in_list, self.on_head, self.alone, self.tab) = (a.selected, a.in_list, a.on_head, a.alone, a.tab);
        (self.basket, self.copies, self.older, self.synced) = (a.basket, a.copies, a.older, a.synced);
        [self.rows, self.list, self.copies_list, self.older_list, self.changes_list] = a.lists;
        (self.hover, self.over, self.seek, self.looked_at, self.over_files, self.chosen_files) = (None, None, None, None, None, None);
        (self.over_group, self.anchor, self.sweep) = (None, None, None);
        (self.basket_before, self.older_before, self.older_back, self.copies_before) = (None, None, None, None);
        self.age.place();
        self.found_here.clear();
        self.late.clear();
        // (with another filter the marks of what it hides would go; the field takes the text over with the next picture)
        if self.wanted != a.wanted {
            let f = Filter::parse(&a.wanted, &win::day_start);
            (self.odd, self.filter) = (f.odd.clone(), (!f.is_empty()).then(|| Arc::new(f)));
            (self.wanted, self.refill) = (a.wanted.clone(), Some(a.wanted));
        }
        // what went meanwhile
        let t = a.tree;
        let is_gone = |n: NodeId| std::iter::successors(Some(n), |&n| t.parent(n)).any(|n| t.is_gone(n));
        if let Some(up) = std::iter::successors(Some(self.view), |&n| t.parent(n)).filter(|&n| t.is_gone(n)).last() {
            (self.view, self.loose) = (t.parent(up).unwrap_or(0), None);
        }
        self.history.retain(|h| !is_gone(h.0));
        self.selected = self.selected.filter(|&n| !is_gone(n));
        self.copies.drop_gone(&t);
        self.basket.drop_gone(&t);
        self.older.drop_gone(&t);
        self.relock();
        let (own, others): (Vec<_>, Vec<_>) = a.ended.into_iter().partition(|j| j.is_of(&t));
        for job in own {
            put_back(&job, &t, None, &mut self.older, &mut self.copies, &mut self.basket);
        }
        self.lay_older();
        self.look_for_moving(others, cx);
        self.follow_searches(cx);
        if a.grew {
            self.copies_again(cx);
        }
        self.find_older(cx);
        self.read_bins(cx);
        self.ask(cx);
        cx.notify();
        true
    }

    /// A folder was chosen to be shown. When it is kept as it was left it is there at once, else it is scanned.
    pub(super) fn scan_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.visit = None;
        self.open_folder(folder, cx);
    }

    fn open_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() == Some(&folder) || !self.come_back(&folder, cx) {
            self.start(folder, cx);
        }
        self.forget_away(cx);
    }

    /// Goes to where a list was chosen: its folder and its view, with the marks and the place in it. From there one button leads back.
    fn go_to_job(&mut self, root: &Path, tab: Tab, cx: &mut Context<Self>) {
        self.over = None;
        if self.root.as_deref() != Some(root) {
            self.visit = self.root.clone().filter(|_| self.tree.is_some());
            self.open_folder(root.to_path_buf(), cx);
        }
        self.go_to(tab, cx);
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.visit.take() else { return };
        self.over = None;
        self.open_folder(root, cx);
    }

    // ---- the lines over the views

    /// What a list is about, in a few words: where it is, and what it was chosen in.
    fn job_words(&self, root: &Path, job: Option<&Job>, tab: Tab) -> String {
        let place = root.to_string_lossy().replace(char::is_control, " ");
        let what = match (job.and_then(|j| j.moving.name.clone()), tab) {
            (Some(name), _) => name,
            (None, Tab::Older) => say("Older versions").into(),
            (None, Tab::Copies) => say("Duplicates").into(),
            (None, _) => match job { Some(j) => text::items(j.items.len() as u64), None => return place },
        };
        format!("{place} · {what}")
    }

    fn is_at(&self, root: &Path, tab: Tab) -> bool {
        self.root.as_deref() == Some(root) && self.tab == tab
    }

    /// How high the lines over the views are, for what is reckoned and not measured.
    pub(super) fn lines_over(&self) -> f32 {
        let lines = usize::from(self.is_moving()) + self.done.len();
        LINE * self.look.text * lines.max(usize::from(self.visit.is_some())) as f32
    }

    /// In every view and on the first screen: what goes to the bin and how far it is, what came of it, and the way there and back.
    pub(super) fn moving_lines(&self, cx: &Context<Self>) -> Option<Div> {
        let l = &self.look;
        let room = self.wide / l.text;
        self.keys.draws(Area::Lines);
        let line = || h_flex().flex_shrink_0().w_full().h(self.px(LINE)).px(px(12.)).gap(px(10.)).whitespace_nowrap().border_b_1().border_color(l.divider);
        let cut = |s: String| div().min_w_0().overflow_hidden().text_ellipsis().child(s);
        // (all of it over the words alone: over the whole line it would cover what the buttons open)
        let whole = |d: Div, id: (&'static str, u64), s: String| d.id(id).tooltip(Self::tip(s));
        let button = |id: (&'static str, u64), icon: Option<I>, name: String| self.small_button(id, icon, name);
        let mut lines: Vec<AnyElement> = Vec::new();
        // (one way back is enough, in the first line)
        let shown = self.jobs.first().map(|j| &j.root).filter(|_| self.jobs.first().is_some_and(|j| !self.is_at(&j.root, j.tab)));
        let mut back = self.visit.clone().filter(|r| self.root.as_ref() != Some(r) && shown != Some(r)).map(|r| {
            let name = say("Back to {name}").replace("{name}", &r.to_string_lossy().replace(char::is_control, " "));
            button(("mv-back", 0), Some(I::ArrowLeft.along_reading(gpui::layout_rtl())), name).on_click(cx.listener(|v, _, _, cx| v.go_back(cx)))
        });
        if let Some(j) = self.jobs.first() {
            let m = &j.moving;
            let (root, tab, waiting) = (j.root.clone(), j.tab, self.jobs.len() - 1);
            let far = if m.name.is_some() { format!("{} · {} s", text::size(m.size), m.seconds()) } else {
                let mut s = text::part_of(&text::count(m.done()), &text::count(m.all));
                if room >= 1000. {
                    s += &format!(" · {}", text::part_of(&text::size(m.sent()), &text::size(m.size)));
                }
                m.left().filter(|_| room >= 860.).map_or(s.clone(), |t| format!("{s} · {}", left_words(t)))
            };
            let there = (!self.is_at(&root, tab)).then(|| {
                let root = root.clone();
                button(("mv-show", 0), Some(I::ListTree), say("Show").into()).on_click(cx.listener(move |v, _, _, cx| v.go_to_job(&root, tab, cx)))
            });
            let words = format!("{} {}", say("Moving to Recycle Bin:"), self.job_words(&root, Some(j), tab));
            lines.push(line().bg(l.selection).id("mv-line").when(there.is_some(), |d| d.cursor_pointer().on_click(cx.listener(move |v, _, _, cx| v.go_to_job(&root, tab, cx))))
                .child(Icon::new(I::Trash).size(self.px(16.)).text_color(l.accent))
                .child(whole(cut(words.clone()).font_weight(FontWeight::SEMIBOLD), ("mv-words", 0), words))
                // (of a single thing nobody knows how far it is: the seconds show that it goes on)
                .child(if m.name.is_none() { h_flex().flex_1().min_w(px(50.)).child(self.bar(m.done() as f32 / m.all.max(1) as f32, l.accent)) } else { div().flex_1() })
                .child(div().flex_shrink_0().text_color(l.ink2).child(far))
                .children(back.take()).children(there)
                .when(waiting > 0, |d| d.child(button(("mv-queue", 0), Some(I::Clock), say("Waiting: {n}").replace("{n}", &text::count(waiting as u64))).on_click(cx.listener(|v, _, _, cx| {
                    cx.stop_propagation();
                    v.over = if matches!(v.over, Some(Over::Queue)) { None } else { Some(Over::Queue) };
                    cx.notify();
                }))))
                .child(button(("mv-stop", 0), Some(I::CircleX), if waiting > 0 { say("Stop all") } else { say("Stop") }.into()).when(m.is_stopped(), |d| d.opacity(0.5)).on_click(cx.listener(|v, _, _, cx| {
                    cx.stop_propagation();
                    v.stop_all(cx);
                })))
                .into_any_element());
        }
        for d in self.done.iter().rev() {
            let id = d.id;
            let (root, tab) = (d.root.clone(), d.tab);
            let there = (!self.is_at(&root, tab)).then(|| button(("done-show", id), Some(I::ListTree), say("Show").into()).on_click(cx.listener(move |v, _, _, cx| v.go_to_job(&root, tab, cx))));
            let how = if d.left > 0 { say("Moved: {n}. Not moved: {m}.").replace("{n}", &text::count(d.gone)).replace("{m}", &text::count(d.left)) } else {
                say("Moved to the Recycle Bin: {items}").replace("{items}", &format!("{} · {}", text::items(d.gone), text::size(d.freed)))
            };
            let words = format!("{how}  {}", self.job_words(&d.root, None, d.tab));
            let (icon, ink) = if d.said.is_some() { (I::TriangleAlert, l.caution()) } else { (I::CircleCheck, l.accent) };
            lines.push(line().bg(l.content).child(Icon::new(icon).size(self.px(16.)).text_color(ink))
                .child(whole(cut(how).text_color(l.ink).font_weight(FontWeight::SEMIBOLD), ("done-words", id), words.clone())).child(whole(cut(self.job_words(&d.root, None, d.tab)).flex_1().text_color(l.ink2), ("done-place", id), words))
                .children(back.take())
                .children(d.said.clone().map(|s| button(("done-why", id), None, say("Why?").into()).on_click(cx.listener(move |v, _, _, cx| {
                    v.over = Some(Over::Problem(s.clone()));
                    cx.notify();
                }))))
                .children(there)
                .child(button(("done-close", id), Some(I::X), String::new()).on_click(cx.listener(move |v, _, _, cx| {
                    v.done.retain(|d| d.id != id);
                    v.forget_away(cx);
                    cx.notify();
                })))
                .into_any_element());
        }
        if let Some(back) = back {
            lines.push(line().bg(l.content).child(back).child(div().flex_1()).child(button(("back-close", 0), Some(I::X), String::new()).on_click(cx.listener(|v, _, _, cx| {
                v.visit = None;
                v.forget_away(cx);
                cx.notify();
            }))).into_any_element());
        }
        (!lines.is_empty()).then(|| v_flex().flex_shrink_0().w_full().children(lines))
    }

    pub(super) fn small_button(&self, id: (&'static str, u64), icon: Option<I>, name: String) -> Stateful<Div> {
        let l = &self.look;
        self.reach(h_flex().id(id)).flex_shrink_0().h(self.px(26.)).px(px(8.)).gap(px(6.)).rounded(px(6.)).border_1().border_color(l.border).bg(l.card).cursor_pointer().hover(|s| s.bg(l.hover))
            .children(icon.map(|i| Icon::new(i).size(self.px(14.)).text_color(l.ink2))).when(!name.is_empty(), |d| d.child(name))
    }

    /// All that goes and waits, in its order, each with a way out.
    pub(super) fn queue_panel(&self, cx: &Context<Self>) -> Div {
        let l = &self.look;
        self.keys.scrolls(&self.keys.panel_at);
        let rows = self.jobs.iter().enumerate().map(|(i, j)| {
            let id = j.id;
            let note = if i == 0 { text::part_of(&text::count(j.moving.done()), &text::count(j.moving.all)) } else { text::count(j.moving.all) };
            h_flex().id(("queue", id)).w_full().flex_shrink_0().h(self.px(34.)).pl(px(10.)).pr(px(4.)).gap(px(10.)).rounded(px(5.)).hover(|s| s.bg(l.hover))
                .child(Icon::new(if i == 0 { I::Trash } else { I::Clock }).size(self.px(15.)).text_color(if i == 0 { l.accent } else { l.ink2 }))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(self.job_words(&j.root, Some(j), j.tab)))
                .child(div().flex_shrink_0().text_color(l.ink2).child(format!("{note} · {}", text::size(j.moving.size))))
                .child(self.reach(div().id(("queue-out", id))).size(self.px(24.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(5.)).hover(|s| s.bg(l.selection))
                    .tooltip(Self::tip(if i == 0 { say("Stop") } else { say("Remove from the list") })).child(Icon::new(I::X).size(self.px(14.)).text_color(l.ink2))
                    // (the second click of a double one would take out the next)
                    .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| if e.click_count() == 1 { v.drop_job(id, cx) })))
        });
        self.panel().p(px(6.)).w(self.px(520.)).child(v_flex().id("queue-rows").max_h(self.px(330.)).overflow_y_scroll().track_scroll(&self.keys.panel_at).children(rows))
    }

    /// Why nothing more can be done with an entry of the scan shown: it is on its way.
    pub(super) fn why_locked(&self, n: NodeId) -> Option<String> {
        self.lock.has(n).then(|| say("Already on its way to the Recycle Bin").into())
    }

    /// The sign in the place of a box: what it stands for goes or waits.
    pub(super) fn going_sign(&self, id: &'static str, at: usize) -> Stateful<Div> {
        div().id((id, at)).size(self.px(17.)).flex_shrink_0().flex().items_center().justify_center().child(Icon::new(I::Clock).size(self.px(14.)).text_color(self.look.accent)).tooltip(Self::tip(say("Already on its way to the Recycle Bin")))
    }

    // ---- closing the window

    /// Whether the window has to ask first. Single things that were said yes to go in any case, as they always did.
    pub(super) fn asks_before_close(&self) -> bool {
        !crate::page::embedded() && self.jobs.iter().any(|j| j.moving.name.is_none() && !j.moving.is_stopped())
    }

    /// The window closes. `finish`: all that was said yes to still goes, one list after another, without a window; else only single things.
    pub(super) fn end_jobs(&mut self, finish: bool) {
        if !finish {
            self.jobs.iter().filter(|j| j.moving.name.is_none()).for_each(|j| j.moving.stop());
        }
        let jobs = self.jobs.clone();
        if !jobs.is_empty() {
            // (held until the last one is done: the program ends only then. One that goes already is only waited for)
            let busy = recycle::Busy::new();
            std::thread::spawn(move || {
                let _busy = busy;
                for j in &jobs {
                    if j.run().is_none() {
                        j.wait();
                    }
                }
                // (the program ends now, which gives a large tree back at once)
                std::mem::forget(jobs);
            });
        }
        // (the program ends now: Windows takes back a large tree at once, entry by entry it takes seconds)
        self.away.iter().map(|a| &a.tree).chain(&self.tree).for_each(|t| std::mem::forget(t.clone()));
    }

    pub(super) fn close_window(&mut self, finish: bool, window: &mut Window) {
        self.over = None;
        self.before_close(finish, window);
        window.remove_window();
    }

    /// The question about it.
    pub(super) fn closing_card(&self) -> Card {
        let left: u64 = self.jobs.iter().map(|j| j.moving.all - j.moving.done().min(j.moving.all)).sum();
        let text = say("Still to be moved to the Recycle Bin: {items}").replace("{items}", &text::items(left));
        Card { text: vec![text], main: Some((say("Finish in background"), false)), other: Some(say("Stop")), ..Card::new(Tone::Bin, say("Close RustyTree?"), say("Cancel")) }
    }
}

/// What of a list did not go gets back into the scan `t` as it was before.
fn put_back(job: &Job, t: &Arc<Tree>, found: Option<&HashMap<NodeId, NodeId>>, older: &mut Older, copies: &mut Copies, basket: &mut Basket) {
    let left = left_of(job, t, found);
    if left.is_empty() {
        return;
    }
    match &job.what {
        What::Older(..) => older.mark_these(&left),
        What::Copies(_) => copies.mark_these(&left),
        // (collected things of another scan of the folder have other numbers there: they are not looked for)
        What::Each(_) => if job.is_of(t) {
            for i in &job.basket {
                let files: Vec<_> = i.files.iter().copied().filter(|f| left.contains(&f.0)).collect();
                if !files.is_empty() {
                    basket.add(t, basket::Item { name: i.name.clone(), files });
                }
            }
        },
    }
}

fn left_words(t: Duration) -> String {
    match t.as_secs() {
        s if s < 60 => say("less than a minute left").into(),
        s => say("about {n} min left").replace("{n}", &text::count(s.div_ceil(60))),
    }
}
