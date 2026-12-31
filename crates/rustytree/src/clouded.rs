//! What is in a cloud too, said before it goes: in the questions about the bin, and by a small sign in the lists.

use super::*;

/// The rows of a question that are in a cloud too.
pub(super) struct Clouded {
    rows: Vec<bool>,
    /// How many, and with which services.
    n: u64,
    services: String,
}

/// The very same question, not one that looks like it.
fn is_same(a: &Over, b: &Over) -> bool {
    match (a, b) {
        (Over::Delete(a, _, _), Over::Delete(b, _, _)) => a == b,
        (Over::DeleteNumbered(a), Over::DeleteNumbered(b)) => Rc::ptr_eq(a, b),
        (Over::DeleteOlder(a), Over::DeleteOlder(b)) => Rc::ptr_eq(a, b),
        (Over::DeleteBasket(a), Over::DeleteBasket(b)) => Rc::ptr_eq(a, b),
        (Over::DeleteCopies(_, _, _, a), Over::DeleteCopies(_, _, _, b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

/// The first entry of what each row stands for.
fn firsts(files: &[(NodeId, Checked)], each: &[usize]) -> Vec<NodeId> {
    let mut from = 0;
    each.iter().filter_map(|n| {
        let first = files.get(from).map(|f| f.0);
        from += n;
        first
    }).collect()
}

impl View {
    /// Worked out once for each question: it can be about thousands.
    fn cloud_rows(&self, over: &Over) -> Option<Rc<Clouded>> {
        let t = self.tree.as_ref().filter(|_| !self.synced.is_empty())?;
        let mut known = self.cloud_asked.borrow_mut();
        if let Some((_, c)) = known.as_ref().filter(|k| is_same(&k.0, over)) {
            return Some(c.clone());
        }
        let nodes = match over {
            Over::Delete(n, _, _) => vec![*n],
            Over::DeleteNumbered(g) => g.files.iter().map(|f| f.0).collect(),
            Over::DeleteOlder(g) => firsts(&g.files, &g.each),
            Over::DeleteBasket(g) => firsts(&g.files, &g.each),
            Over::DeleteCopies(_, _, _, nodes) => nodes.to_vec(),
            _ => return None,
        };
        let with: Vec<Option<&Arc<str>>> = nodes.iter().map(|&n| self.synced.of_entry(t, n)).collect();
        let mut services: Vec<&str> = with.iter().flatten().map(|s| &***s).collect();
        let n = services.len() as u64;
        services.sort_unstable();
        services.dedup();
        let c = Rc::new(Clouded { rows: with.iter().map(Option::is_some).collect(), n, services: services.join(", ") });
        *known = Some((over.clone(), c.clone()));
        Some(c)
    }

    /// The question with what is to be said of a cloud, and the way to leave that out where something else is left.
    pub(super) fn clouded_card(&self, over: &Over, card: Card) -> Card {
        let Some(c) = self.cloud_rows(over).filter(|c| c.n > 0) else { return card };
        let words = older::synced_words(&c.services);
        let how_many = match over {
            _ if c.rows.len() == 1 => None,
            Over::DeleteOlder(_) => Some(text::versions(c.n)),
            Over::DeleteBasket(_) => Some(text::items(c.n)),
            _ => Some(text::files(c.n)),
        };
        let mut caution = card.caution;
        caution.push(how_many.map_or_else(|| words.clone(), |n| format!("{n} · {words}")));
        let some_stay = (c.n as usize) < c.rows.len();
        Card { caution, tone: if card.tone == Tone::Bin { Tone::Warning } else { card.tone }, other: some_stay.then(|| say("Leave those out")).or(card.other), ..card }
    }

    pub(super) fn leave_clouded_out(&mut self, cx: &mut Context<Self>) {
        let Some(over) = self.over.clone() else { return };
        let Some(c) = self.cloud_rows(&over).filter(|c| c.n > 0 && (c.n as usize) < c.rows.len()) else { return };
        cx.notify();
        self.ask_menu = None;
        let goes = |i: usize| c.rows.get(i) == Some(&true);
        match over {
            Over::DeleteNumbered(g) => self.over = Some(Over::DeleteNumbered(Rc::new(g.without(goes)))),
            Over::DeleteBasket(g) => {
                let out: HashSet<NodeId> = firsts(&g.files, &g.each).into_iter().enumerate().filter(|x| goes(x.0)).map(|x| x.1).collect();
                self.basket.items.retain(|x| x.files.iter().all(|f| !out.contains(&f.0)));
                self.over = Some(Over::DeleteBasket(Rc::new(g.without(goes))));
            }
            Over::DeleteOlder(g) => {
                firsts(&g.files, &g.each).into_iter().enumerate().filter(|x| goes(x.0)).for_each(|x| self.older.unmark(x.1));
                self.over = Some(Over::DeleteOlder(Rc::new(g.without(goes))));
            }
            // (asked anew from the marks, as with a row that is left out)
            Over::DeleteCopies(_, _, only, nodes) => {
                nodes.iter().enumerate().filter(|x| goes(x.0)).for_each(|x| self.copies.unmark(*x.1));
                self.over = None;
                self.ask_delete_copies(only, cx);
            }
            _ => {}
        }
        if self.peek {
            self.preview.close();
        }
    }

    /// In a list, beside what is in a cloud too.
    pub(super) fn cloud_sign(&self, id: &'static str, at: usize, n: NodeId) -> Option<Stateful<Div>> {
        let service = self.synced.of_entry(self.tree.as_ref()?, n)?;
        Some(div().id((id, at)).flex_shrink_0().child(Icon::new(I::Cloud).size(self.px(14.)).text_color(self.look.ink3)).tooltip(Self::tip(older::synced_words(service))))
    }
}
