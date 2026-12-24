//! In which order the cards run. A line that leads back to an earlier card makes a loop: it is
//! left out of the order, and `run.rs` follows it when a step fails.

use std::collections::{HashMap, HashSet};

use crate::workflow::{Card, Workflow};

pub struct Order<'a> {
    workflow: &'a Workflow,
    /// Every card but groups and notes, earliest first.
    pub ids: Vec<&'a str>,
    /// Lines that lead back, as (from, to).
    pub back: HashSet<(&'a str, &'a str)>,
    /// For each card, those with a line to it that does not lead back.
    leads: HashMap<&'a str, Vec<&'a Card>>,
}

impl<'a> Order<'a> {
    pub fn new(workflow: &'a Workflow) -> Self {
        let cards = || workflow.cards.iter().filter(|card| !is_area(card));
        let has_line: HashSet<&str> = cards().flat_map(|c| &c.to).map(String::as_str).collect();
        // Start where nothing leads to, then anywhere, for workflows that are only a loop
        let first = cards().filter(|card| !has_line.contains(card.id.as_str()));
        let mut order = Self {
            workflow,
            ids: Vec::new(),
            back: HashSet::new(),
            leads: HashMap::new(),
        };
        let mut open = HashMap::new();
        for card in first.chain(cards()) {
            order.visit(card, &mut open);
        }
        for card in cards() {
            for to in card.to.iter().map(String::as_str) {
                if !order.back.contains(&(card.id.as_str(), to)) {
                    order.leads.entry(to).or_default().push(card);
                }
            }
        }
        // Without the lines back there is always a card that waits for nothing
        let mut left: Vec<&Card> = cards().collect();
        let mut done: HashSet<&str> = HashSet::new();
        while !left.is_empty() {
            let ready = |card: &&Card| order.before(&card.id).all(|c| done.contains(&*c.id));
            let next = left.remove(left.iter().position(ready).unwrap_or(0));
            done.insert(&next.id);
            order.ids.push(&next.id);
        }
        order
    }

    /// Goes along the lines, depth first, to find those that lead back. `open` says whether a card is still being looked at.
    fn visit(&mut self, start: &'a Card, open: &mut HashMap<&'a str, bool>) {
        if open.contains_key(start.id.as_str()) {
            return;
        }
        open.insert(&start.id, true);
        let mut path = vec![(start, 0)];
        while let Some((card, next)) = path.last_mut() {
            let from = *card;
            let Some(to) = from.to.get(*next) else {
                open.insert(&from.id, false);
                path.pop();
                continue;
            };
            *next += 1;
            match (open.get(to.as_str()), self.workflow.card(to)) {
                (Some(true), _) => {
                    self.back.insert((&from.id, to));
                }
                (None, Some(card)) => {
                    open.insert(to, true);
                    path.push((card, 0));
                }
                _ => {}
            }
        }
    }

    /// The cards that must be finished before this one.
    pub fn before(&self, id: &str) -> impl Iterator<Item = &'a Card> {
        self.leads.get(id).into_iter().flatten().copied()
    }

    /// The cards that wait for this one.
    pub fn after(&self, card: &'a Card) -> impl Iterator<Item = &'a Card> {
        let id = card.id.as_str();
        let cards = self.workflow.after(card);
        cards.filter(move |next| !self.back.contains(&(id, next.id.as_str())))
    }

    /// Everything that comes before a card, however far.
    pub fn all_before(&self, id: &'a str) -> Vec<&'a Card> {
        self.reach(id, |id| self.before(id).collect())
    }

    /// Everything that comes after a card, however far.
    pub fn all_after(&self, id: &'a str) -> Vec<&'a Card> {
        self.reach(id, |id| {
            let card = self.workflow.card(id);
            card.map_or(Vec::new(), |card| self.after(card).collect())
        })
    }

    fn reach(&self, id: &'a str, next: impl Fn(&'a str) -> Vec<&'a Card>) -> Vec<&'a Card> {
        let mut found: Vec<&Card> = Vec::new();
        let mut seen = HashSet::from([id]);
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            for card in next(id) {
                if seen.insert(&card.id) {
                    found.push(card);
                    open.push(&card.id);
                }
            }
        }
        found
    }

    /// The steps whose results a card gets, looking through data cards.
    pub fn steps_before(&self, id: &'a str) -> Vec<&'a Card> {
        let mut steps: Vec<&Card> = Vec::new();
        let mut seen = HashSet::new();
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            for card in self.before(id) {
                if !seen.insert(card.id.as_str()) {
                    continue;
                }
                match card.is_step() {
                    true => steps.push(card),
                    false => open.push(&card.id),
                }
            }
        }
        steps
    }

    /// The loops, each with the card it goes back to and every card inside it.
    pub fn loops(&self) -> Vec<Loop<'a>> {
        let mut loops: Vec<Loop> = Vec::new();
        for id in &self.ids {
            for (from, to) in self.back.iter().filter(|(from, _)| from == id) {
                let after: HashSet<_> = self.all_after(to).iter().map(|c| c.id.as_str()).collect();
                let before: HashSet<_> = self
                    .all_before(from)
                    .iter()
                    .map(|c| c.id.as_str())
                    .collect();
                let inside = |id: &&str| {
                    (*id == *to || after.contains(id)) && (id == from || before.contains(id))
                };
                loops.push(Loop {
                    from,
                    to,
                    cards: self.ids.iter().copied().filter(inside).collect(),
                });
            }
        }
        loops
    }
}

#[derive(Debug, PartialEq)]
pub struct Loop<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub cards: Vec<&'a str>,
}

fn is_area(card: &Card) -> bool {
    card.is(crate::cards::Kind::Area)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::flow;

    fn ids(cards: Vec<&Card>) -> String {
        let mut ids: Vec<_> = cards.iter().map(|card| card.id.as_str()).collect();
        ids.sort();
        ids.join(" ")
    }

    #[test]
    fn cards_come_after_everything_that_leads_to_them() {
        let made = flow("a:ask>b,c b:logs>d c:logs>d d:text>e e:command g:group");
        let order = Order::new(&made);
        let at = |id: &str| order.ids.iter().position(|other| *other == id).unwrap();
        assert_eq!(order.ids.len(), 5, "no group");
        for (first, second) in [("a", "b"), ("a", "c"), ("b", "d"), ("c", "d"), ("d", "e")] {
            assert!(at(first) < at(second));
        }
        assert!(order.back.is_empty() && order.loops().is_empty());
        assert_eq!(ids(order.all_before("d")), "a b c");
        assert_eq!(ids(order.all_after("a")), "b c d e");
        assert_eq!(ids(order.steps_before("e")), "b c");
        assert_eq!(ids(order.before("d").collect()), "b c");
        assert_eq!(ids(order.after(made.card("a").unwrap()).collect()), "b c");
    }

    #[test]
    fn a_line_back_makes_a_loop() {
        let made = flow("s:ask>a a:code>b b:test>r r:report>a,c c:notify x:logs>b");
        let order = Order::new(&made);
        assert_eq!(order.back, HashSet::from([("r", "a")]));
        let expected = Loop {
            from: "r",
            to: "a",
            cards: vec!["a", "b", "r"],
        };
        assert_eq!(order.loops(), [expected]);
        assert_eq!(ids(order.steps_before("a")), "s");
        assert_eq!(ids(order.after(made.card("r").unwrap()).collect()), "c");
        assert_eq!(ids(order.all_before("a")), "s");
    }

    #[test]
    fn only_a_loop_still_has_an_order() {
        let made = flow("a:logs>b b:logs>a");
        let order = Order::new(&made);
        assert_eq!(order.ids, ["a", "b"]);
        assert_eq!(order.loops()[0].cards, ["a", "b"]);
    }
}
