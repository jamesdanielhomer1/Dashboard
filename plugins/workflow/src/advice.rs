//! What is worth a second look in a workflow. Fixed rules, not AI. A suggestion can be applied,
//! by the page and by the command `fix`.

use std::collections::HashSet;

use serde::Serialize;

use crate::{
    cards::{Kind, READ_ONLY, RETRY_LIMIT, TOKEN_BUDGET, card_type},
    order::Order,
    place::{self, Area},
    workflow::{Card, Workflow, new_id},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Suggestion {
    /// Names it for `fix`.
    pub fix: String,
    pub problem: String,
    pub why: String,
    /// What applying it does, as the text of a button.
    pub would: String,
    #[serde(skip)]
    does: Does,
}

#[derive(Clone, Debug, PartialEq)]
enum Does {
    AddBefore(String, &'static str),
    AddAfter(String, &'static str),
    Control(Vec<String>, &'static str),
}

#[derive(Debug, PartialEq, Serialize)]
pub struct LooseEnd {
    pub problem: &'static str,
    pub cards: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Advice {
    pub suggestions: Vec<Suggestion>,
    pub loose_ends: Vec<LooseEnd>,
    pub good: Vec<&'static str>,
}

fn asks_first(card: &Card) -> bool {
    matches!(card.kind.as_str(), "approve" | "choose")
}

fn writes(card: &Card) -> bool {
    matches!(card.kind.as_str(), "code" | "generate")
}

fn checks_text(card: &Card) -> bool {
    matches!(card.kind.as_str(), "verify" | "test" | "edit")
}

/// The longest row of AI steps that ends here, with no person between them.
fn row<'a>(order: &Order<'a>, card: &'a Card) -> Vec<&'a Card> {
    let mut rows = vec![(card, vec![card])];
    let mut longest = vec![card];
    // Rows can only branch so far before it stops mattering how long they are
    let mut tries = 0;
    while let Some((card, row)) = rows.pop() {
        tries += 1;
        let before = order.steps_before(&card.id);
        if row.len() > longest.len() {
            longest = row.clone();
        }
        if tries > 2000 || before.iter().any(|step| step.is(Kind::Human)) {
            continue;
        }
        for step in before.into_iter().filter(|step| step.is(Kind::Ai)) {
            rows.push((step, [vec![step], row.clone()].concat()));
        }
    }
    longest
}

pub fn look(workflow: &Workflow) -> Advice {
    let order = Order::new(workflow);
    let cards: Vec<&Card> = order
        .ids
        .iter()
        .filter_map(|id| workflow.card(id))
        .collect();
    let ai: Vec<&Card> = cards
        .iter()
        .copied()
        .filter(|card| card.is(Kind::Ai))
        .collect();
    // A snapshot is itself the way back
    let risky = |card: &&Card| card.changes_server() && card.kind != "snapshot";
    let risky: Vec<&Card> = cards.iter().copied().filter(risky).collect();
    let mut suggestions = Vec::new();
    let mut suggest = |fix: String, problem: String, why: String, would: &str, does: Does| {
        suggestions.push(Suggestion {
            fix,
            problem,
            why,
            would: would.into(),
            does,
        });
    };

    let rows = ai.iter().map(|card| row(&order, card));
    let longest = rows.reduce(|a, b| if b.len() > a.len() { b } else { a });
    if let Some(row) = longest.filter(|row| row.len() > 2) {
        let names: Vec<_> = row.iter().map(|card| card.title()).collect();
        let last = &row[row.len() - 1].id;
        suggest(
            format!("chain:{last}"),
            format!("{} AI steps in a row with no person checking", row.len()),
            format!(
                "{}. A mistake in the first one carries through to the last.",
                names.join(", then ")
            ),
            "Add approval",
            Does::AddBefore(last.clone(), "approve"),
        );
    }
    for card in &risky {
        let before = order.all_before(&card.id);
        if !before.iter().any(|card| card.kind == "snapshot") {
            suggest(
                format!("snap:{}", card.id),
                format!("{} has no restore point", card.title()),
                "This step changes the server. A snapshot first gives you a way back.".into(),
                "Add snapshot",
                Does::AddBefore(card.id.clone(), "snapshot"),
            );
        }
        if !before.iter().any(|card| asks_first(card)) {
            suggest(
                format!("appr:{}", card.id),
                format!("{} runs without asking you", card.title()),
                "This step changes the server and no person approves it first.".into(),
                "Add approval",
                Does::AddBefore(card.id.clone(), "approve"),
            );
        }
    }
    let unchecked = |card: &&&Card| {
        writes(card)
            && !order
                .all_after(&card.id)
                .iter()
                .any(|card| checks_text(card))
    };
    for card in ai.iter().filter(unchecked) {
        let (kind, why, would) = match card.kind.as_str() {
            "code" => (
                "test",
                "Run the tests on the change before anyone relies on it.",
                "Add tests",
            ),
            _ => (
                "verify",
                "Compare the text with its sources before it goes out.",
                "Add a check",
            ),
        };
        suggest(
            format!("ver:{}", card.id),
            format!("Nothing checks the output of {}", card.title()),
            why.into(),
            would,
            Does::AddAfter(card.id.clone(), kind),
        );
    }
    let has_budget = ai.iter().any(|card| card.has(TOKEN_BUDGET));
    if !ai.is_empty() && !has_budget {
        suggest(
            "budget".into(),
            "No AI step has a token budget".into(),
            "One long run could use far more than you expect.".into(),
            "Add to all AI steps",
            Does::Control(
                ai.iter().map(|card| card.id.clone()).collect(),
                TOKEN_BUDGET,
            ),
        );
    }
    for step in endless(workflow, &order) {
        suggest(
            format!("loop:{}", step.id),
            "This workflow loops with no limit".into(),
            format!(
                "{} can repeat forever if its check never passes.",
                step.title()
            ),
            "Add retry limit",
            Does::Control(vec![step.id.clone()], RETRY_LIMIT),
        );
    }

    let mut good = Vec::new();
    let mut found = |yes: bool, text: &'static str| good.extend(yes.then_some(text));
    let always = |test: fn(&Card) -> bool| {
        let covered = |card: &&Card| order.all_before(&card.id).iter().any(|card| test(card));
        !risky.is_empty() && risky.iter().all(covered)
    };
    found(
        always(asks_first),
        "A person approves every change to the server",
    );
    found(
        always(|card| card.kind == "snapshot"),
        "A restore point is saved before every change",
    );
    let has_index = |card: &&Card| order.all_before(&card.id).iter().any(|c| c.kind == "index");
    found(
        ai.iter().any(has_index),
        "AI steps use your own reference data",
    );
    let reports = |card: &&Card| {
        let tells = matches!(card.kind.as_str(), "notify" | "tile" | "chat");
        tells && order.all_before(&card.id).iter().any(|card| card.is_step())
    };
    found(
        cards.iter().any(reports),
        "The result is reported back to you",
    );
    let all_checked =
        ai.iter().any(|card| writes(card)) && ai.iter().filter(unchecked).count() == 0;
    found(all_checked, "AI output is checked before it is used");
    found(has_budget, "AI spending has a limit");

    let connected: HashSet<&str> = (cards.iter())
        .filter(|card| !card.to.is_empty())
        .flat_map(|card| card.to.iter().chain([&card.id]))
        .map(String::as_str)
        .collect();
    let end = |problem: &'static str, test: &dyn Fn(&Card) -> bool| {
        let cards = cards
            .iter()
            .filter(|card| test(card))
            .map(|card| card.id.clone());
        LooseEnd {
            problem,
            cards: cards.collect(),
        }
    };
    let alone = |card: &Card| !connected.contains(card.id.as_str());
    let mut loose_ends = vec![
        end("Steps with nobody assigned", &|card| {
            card.is_step() && card.who.is_empty()
        }),
        end("Cards with no lines", &alone),
        end("Data nothing uses", &|card| {
            card.is(Kind::Data) && !alone(card) && card.to.is_empty()
        }),
    ];
    loose_ends.retain(|end| !end.cards.is_empty());
    Advice {
        suggestions,
        loose_ends,
        good,
    }
}

/// For each loop without a retry limit, the first step in it. A run refuses these.
pub fn endless<'a>(workflow: &'a Workflow, order: &Order<'a>) -> Vec<&'a Card> {
    let mut found: Vec<&Card> = Vec::new();
    for part in order.loops() {
        let mut steps = part
            .cards
            .iter()
            .filter_map(|id| workflow.card(id))
            .filter(|c| c.is_step());
        let first = steps.clone().next();
        if !steps.any(|card| card.has(RETRY_LIMIT))
            && let Some(first) = first
            && !found.contains(&first)
        {
            found.push(first);
        }
    }
    found
}

/// Applies a suggestion. Gives the ids of the cards it added or changed.
pub fn apply(workflow: &mut Workflow, suggestion: &Suggestion) -> Vec<String> {
    match &suggestion.does {
        Does::Control(ids, control) => {
            for id in ids {
                if let Some(card) = workflow.card_mut(id) {
                    card.controls.push(control.to_string());
                }
            }
            ids.clone()
        }
        Does::AddBefore(id, kind) => add_before(workflow, id, kind),
        Does::AddAfter(id, kind) => add_after(workflow, id, kind),
    }
}

/// A new card of this type, with its usual name and a free id.
pub fn new_card(workflow: &Workflow, kind: &str) -> Card {
    let title = card_type(kind).map_or("", |card| card.title);
    let taken = workflow.cards.iter().map(|card| card.id.clone()).collect();
    let about = card_type(kind).map_or("", |card| card.about);
    let area = card_type(kind).is_some_and(|card| card.kind == Kind::Area);
    Card {
        id: new_id(if kind == "note" { "note" } else { title }, &taken),
        kind: kind.into(),
        name: title.into(),
        description: if area { String::new() } else { about.into() },
        ..Card::default()
    }
}

/// Adds a step and the data card for its result near `beside`. Gives both ids.
fn add_pair(workflow: &mut Workflow, beside: &str, kind: &str, side: i64) -> [String; 2] {
    let place = workflow
        .card(beside)
        .and_then(|card| card.at)
        .unwrap_or_default();
    let mut step = new_card(workflow, kind);
    let want = Area {
        x: place[0] + side,
        y: place[1] - 440,
        w: 290,
        h: 390,
    };
    let [x, y] = place::free(workflow, want);
    step.at = Some([x, y]);
    let gives = step.card_type().gives.unwrap_or("text");
    let id = step.id.clone();
    workflow.cards.push(step);
    let mut data = new_card(workflow, gives);
    let height = workflow
        .card(&id)
        .map_or(0, |card| place::size(workflow, card)[1]);
    data.at = Some([x + 90, y + height + 50]);
    let data_id = data.id.clone();
    if let Some(step) = workflow.card_mut(&id) {
        step.to.push(data_id.clone());
    }
    workflow.cards.push(data);
    [id, data_id]
}

/// The new step gets the same inputs, and the old step waits for its result too.
fn add_before(workflow: &mut Workflow, id: &str, kind: &str) -> Vec<String> {
    let inputs: Vec<String> = {
        let order = Order::new(workflow);
        order.before(id).map(|card| card.id.clone()).collect()
    };
    let [step, data] = add_pair(workflow, id, kind, -60);
    for input in inputs {
        if let Some(card) = workflow.card_mut(&input) {
            card.to.push(step.clone());
        }
    }
    if let Some(card) = workflow.card_mut(&data) {
        card.to.push(id.into());
    }
    vec![step, data]
}

/// The new step gets the results of the old one, and the steps after that wait for it.
fn add_after(workflow: &mut Workflow, id: &str, kind: &str) -> Vec<String> {
    let Some(card) = workflow.card(id) else {
        return Vec::new();
    };
    let order = Order::new(workflow);
    let results: Vec<&Card> = order
        .after(card)
        .filter(|card| card.is(Kind::Data))
        .collect();
    let from = if results.is_empty() {
        vec![card]
    } else {
        results
    };
    let next: Vec<String> = (from.iter())
        .flat_map(|card| order.after(card))
        .filter(|card| card.is_step())
        .map(|card| card.id.clone())
        .collect();
    let from: Vec<String> = from.iter().map(|card| card.id.clone()).collect();
    let [step, data] = add_pair(workflow, id, kind, 60);
    for id in from {
        if let Some(card) = workflow.card_mut(&id) {
            card.to.push(step.clone());
        }
    }
    if let Some(card) = workflow.card_mut(&data) {
        let mut seen = HashSet::new();
        card.to
            .extend(next.into_iter().filter(|id| seen.insert(id.clone())));
    }
    vec![step, data]
}

/// Whether a step is held to only looking. The run passes this on.
pub fn is_read_only(card: &Card) -> bool {
    card.has(READ_ONLY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::flow;

    fn fixes(workflow: &Workflow) -> Vec<String> {
        look(workflow)
            .suggestions
            .into_iter()
            .map(|s| s.fix)
            .collect()
    }

    /// Applies one suggestion and gives the lines that end at a card.
    fn after_fix(workflow: &mut Workflow, fix: &str) -> Vec<String> {
        let advice = look(workflow);
        let suggestion = advice.suggestions.iter().find(|s| s.fix == fix).unwrap();
        let added = apply(workflow, suggestion);
        assert!(!fixes(workflow).contains(&fix.to_string()));
        // It is still a workflow that can be saved
        let json = serde_json::to_value(&*workflow).unwrap();
        assert_eq!(&crate::workflow::from_json(&json).unwrap(), workflow);
        added
    }

    fn lead_to(workflow: &Workflow, id: &str) -> Vec<String> {
        workflow.before(id).map(|card| card.id.clone()).collect()
    }

    #[test]
    fn a_change_wants_a_snapshot_and_a_person() {
        let mut made = flow("a:logs>l l:log>u u:update");
        made.cards[2].runs_on = "web".into();
        assert_eq!(fixes(&made), ["snap:u", "appr:u"]);
        assert_eq!(
            after_fix(&mut made, "appr:u"),
            ["approve-the-change", "decision"]
        );
        assert_eq!(lead_to(&made, "approve-the-change"), ["l"]);
        assert_eq!(lead_to(&made, "u"), ["l", "decision"]);
        after_fix(&mut made, "snap:u");
        let advice = look(&made);
        assert!(
            advice.suggestions.is_empty(),
            "a snapshot needs no snapshot"
        );
        assert!(
            advice
                .good
                .contains(&"A person approves every change to the server")
        );
        assert!(
            advice
                .good
                .contains(&"A restore point is saved before every change")
        );
        let mut reads = flow("u:command");
        reads.cards[0].controls.push(READ_ONLY.into());
        assert!(fixes(&reads).is_empty() && is_read_only(&reads.cards[0]));
        assert!(look(&reads).good.is_empty());
    }

    #[test]
    fn three_ai_steps_in_a_row_want_a_person() {
        let mut made = flow("a:plan>x x:list>b b:classify>c c:summary>n n:notify");
        assert_eq!(fixes(&made), ["chain:c", "budget"]);
        assert!(
            look(&made).suggestions[0]
                .why
                .starts_with("A, then B, then C.")
        );
        after_fix(&mut made, "chain:c");
        assert_eq!(after_fix(&mut made, "budget"), ["a", "b", "c"]);
        assert!(fixes(&made).is_empty());
        let good = look(&made).good;
        assert!(good.contains(&"AI spending has a limit"));
        assert!(good.contains(&"The result is reported back to you"));
        assert_eq!(
            fixes(&flow("a:plan>b b:classify>h h:edit>c c:summary")),
            ["budget"]
        );
    }

    #[test]
    fn what_ai_writes_is_checked() {
        let mut made = flow("a:code>d d:diff>u u:notify b:generate>s s:ask");
        // It changes files, so it needs the same care as any step that changes the server
        assert_eq!(
            fixes(&made),
            ["snap:a", "appr:a", "ver:a", "ver:b", "budget"]
        );
        made.cards[0].controls.push(READ_ONLY.into());
        assert_eq!(fixes(&made), ["ver:a", "ver:b", "budget"]);
        after_fix(&mut made, "ver:b");
        assert_eq!(lead_to(&made, "check-the-result"), ["b"]);
        assert_eq!(lead_to(&made, "s"), ["b", "report"]);
        after_fix(&mut made, "ver:a");
        assert_eq!(lead_to(&made, "run-the-tests"), ["d"]);
        assert!(
            look(&made)
                .good
                .contains(&"AI output is checked before it is used")
        );
        let mut indexed = flow("i:index>a a:summary");
        after_fix(&mut indexed, "budget");
        assert!(
            look(&indexed)
                .good
                .contains(&"AI steps use your own reference data")
        );
    }

    #[test]
    fn the_first_of_the_longest_rows_is_shown() {
        let made = flow("a:plan>b b:plan>c c:plan d:plan>e e:plan>f f:plan");
        assert_eq!(fixes(&made), ["chain:c", "budget"]);
        let split = flow("a:plan>b b:plan>c h:ask>c c:plan");
        assert_eq!(fixes(&split), ["budget"], "a person is in between");
    }

    #[test]
    fn good_things_are_only_listed_when_they_are_there() {
        let mut made = flow("n:notify>h h:approve>u u:command");
        assert_eq!(
            look(&made).good,
            ["A person approves every change to the server"],
            "a card at the start tells nobody about a result"
        );
        made.cards.retain(|card| card.id != "h");
        assert!(look(&made).good.is_empty());
    }

    #[test]
    fn new_cards_go_beside_the_old_one() {
        let mut made = flow("u:update");
        made.cards[0].at = Some([1000, 2000]);
        after_fix(&mut made, "appr:u");
        let step = made.card("approve-the-change").unwrap();
        assert_eq!(step.at, Some([940, 1560]));
        assert_eq!(step.description, "Waits until a person says yes or no");
        let data = made.card("decision").unwrap();
        assert_eq!(data.at, Some([1030, 1740]));
        assert_eq!(new_card(&made, "group").description, "");
        assert_eq!(new_card(&made, "note").id, "note");
    }

    #[test]
    fn a_loop_wants_a_limit() {
        let mut made = flow("a:logs>b b:check>r r:report>a");
        assert_eq!(fixes(&made), ["loop:a"]);
        assert_eq!(after_fix(&mut made, "loop:a"), ["a"]);
        assert_eq!(made.cards[0].controls, [RETRY_LIMIT]);
    }

    #[test]
    fn loose_ends_are_listed() {
        let made = flow("a:ask>t t:text b:ask c:notify g:group");
        let ends = look(&made).loose_ends;
        let ends: Vec<_> = ends
            .iter()
            .map(|end| (end.problem, end.cards.join(" ")))
            .collect();
        assert_eq!(
            ends,
            [
                ("Steps with nobody assigned", "a b".into()),
                ("Cards with no lines", "b c".to_string()),
                ("Data nothing uses", "t".into()),
            ]
        );
        assert_eq!(look(&Workflow::default()).loose_ends, []);
    }
}
