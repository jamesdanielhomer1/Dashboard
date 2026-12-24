//! Where cards go on the canvas. Only the page knows how large a card is drawn, so sizes here
//! are a careful guess, a little on the large side.

use std::collections::{HashMap, HashSet};

use crate::{
    cards::Kind,
    order::Order,
    workflow::{Card, Workflow},
};

/// From one column to the next, and the space around cards.
const COLUMN: i64 = 410;
const SPACE: i64 = 24;
/// A data card sits below its step, a little to the right.
const UNDER: [i64; 2] = [90, 16];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

impl Area {
    fn touches(&self, other: &Self) -> bool {
        self.x < other.x + other.w + SPACE
            && other.x < self.x + self.w + SPACE
            && self.y < other.y + other.h + SPACE
            && other.y < self.y + self.h + SPACE
    }

    fn middle_of(&self, inside: &Self) -> bool {
        let (x, y) = (inside.x + inside.w / 2, inside.y + inside.h / 2);
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

fn lines(text: &str, letters: usize) -> i64 {
    text.lines()
        .map(|line| line.chars().count().div_ceil(letters).max(1) as i64)
        .sum()
}

/// How large a card is drawn, about.
pub fn size(workflow: &Workflow, card: &Card) -> [i64; 2] {
    let kind = card.card_type().kind;
    if kind == Kind::Area {
        let note = card.kind == "note";
        return card
            .size
            .unwrap_or(if note { [200, 120] } else { [360, 260] });
    }
    if !card.is_step() {
        return [
            190,
            46 + 20 * lines(&card.name, 15) + 18 * lines(&card.description, 19),
        ];
    }
    let is_data = |card: &&Card| card.is(Kind::Data);
    let inputs = workflow.before(&card.id).filter(is_data).count() as i64;
    let outputs = workflow.after(card).filter(is_data).count() as i64;
    let part = |count: i64, title: i64| if count > 0 { title + 29 * count } else { 0 };
    let data = part(inputs, 22) + part(outputs, 22) + part((inputs + outputs).min(1), -13);
    let head = 46 + 20 * lines(&card.name, 21) + 18 * lines(&card.description, 27);
    [250, head + data + part(card.controls.len() as i64, 16) + 28]
}

fn area(workflow: &Workflow, card: &Card) -> Option<Area> {
    let [x, y] = card.at?;
    let [w, h] = size(workflow, card);
    Some(Area { x, y, w, h })
}

/// The free spot closest to where something should go. Groups may be written over.
pub fn free(workflow: &Workflow, want: Area) -> [i64; 2] {
    let cards = workflow.cards.iter().filter(|card| card.kind != "group");
    let taken: Vec<_> = cards.filter_map(|card| area(workflow, card)).collect();
    // Rings around the spot, each a step further away; below and to the right come first
    let ways = [
        (0, 1),
        (1, 0),
        (0, -1),
        (1, 1),
        (-1, 0),
        (-1, 1),
        (1, -1),
        (-1, -1),
    ];
    let around = (1..80).flat_map(|ring| ways.map(|(x, y)| [x * ring * 40, y * ring * 40]));
    let mut spots = std::iter::once([0, 0]).chain(around).map(|[x, y]| Area {
        x: want.x + x,
        y: want.y + y,
        ..want
    });
    let spot = spots.find(|spot| !taken.iter().any(|other| other.touches(spot)));
    let spot = spot.unwrap_or(want);
    [spot.x, spot.y]
}

/// Gives a place to every card that has none: beside the card that leads to it, or below
/// everything. If no card has a place yet, they are all lined up.
pub fn fill(workflow: &mut Workflow) {
    let lost = |card: &&Card| card.at.is_none();
    if workflow.cards.iter().all(|card| card.at.is_none()) {
        return tidy(workflow);
    }
    let order: Vec<String> = Order::new(workflow)
        .ids
        .iter()
        .map(|id| id.to_string())
        .collect();
    let areas = workflow.cards.iter().filter(|card| card.is(Kind::Area));
    let ids: Vec<String> = order
        .into_iter()
        .chain(areas.map(|card| card.id.clone()))
        .collect();
    for id in ids {
        let Some(card) = workflow.card(&id).filter(lost) else {
            continue;
        };
        let [w, h] = size(workflow, card);
        let from = workflow
            .before(&id)
            .find_map(|from| Some((from, area(workflow, from)?)));
        let (x, y) = match from {
            Some((from, area)) if from.is_step() && card.is(Kind::Data) => {
                (area.x + UNDER[0], area.y + area.h + UNDER[1] * 2)
            }
            Some((_, area)) => (area.x + area.w + 70, area.y),
            None => {
                let areas = workflow
                    .cards
                    .iter()
                    .filter_map(|card| area(workflow, card));
                let below = areas.clone().map(|area| area.y + area.h).max().unwrap_or(0);
                (areas.map(|area| area.x).min().unwrap_or(0), below + 60)
            }
        };
        let at = free(workflow, Area { x, y, w, h });
        if let Some(card) = workflow.card_mut(&id) {
            card.at = Some(at);
        }
    }
}

/// Lines up the cards in columns, in the order they run. Cards inside a group stay there.
pub fn tidy(workflow: &mut Workflow) {
    let groups: Vec<_> = (workflow.cards.iter())
        .filter(|card| card.kind == "group")
        .filter_map(|card| area(workflow, card))
        .collect();
    let stays = |card: &Card| {
        let area = area(workflow, card);
        area.is_some_and(|area| groups.iter().any(|group| group.middle_of(&area)))
    };
    let order = Order::new(workflow);
    let staying: HashSet<&str> = (workflow.cards.iter())
        .filter(|card| stays(card))
        .map(|card| card.id.as_str())
        .collect();
    // Data cards go below the step they come from
    let mut under: HashMap<&str, Vec<&Card>> = HashMap::new();
    let mut column: HashMap<&str, i64> = HashMap::new();
    let mut columns: Vec<Vec<&Card>> = Vec::new();
    for id in &order.ids {
        let Some(card) = workflow.card(id) else {
            continue;
        };
        let before: Vec<_> = order.before(id).collect();
        let step = before
            .iter()
            .find(|from| from.is_step() && !staying.contains(from.id.as_str()));
        if let Some(step) = step.filter(|_| card.is(Kind::Data)) {
            column.insert(id, column[step.id.as_str()]);
            under.entry(&step.id).or_default().push(card);
            continue;
        }
        let last = before
            .iter()
            .filter_map(|from| column.get(from.id.as_str()))
            .max();
        let at = last.map_or(0, |last| last + 1);
        column.insert(id, at);
        if !staying.contains(id) {
            columns.resize_with(columns.len().max(at as usize + 1), Vec::new);
            columns[at as usize].push(card);
        }
    }
    let top = groups
        .iter()
        .map(|group| group.y + group.h + 60)
        .max()
        .unwrap_or(120);
    let mut places: Vec<(String, [i64; 2])> = Vec::new();
    for (at, cards) in columns.iter().enumerate() {
        let x = at as i64 * COLUMN;
        // Every other column starts lower, so that lines are easier to follow
        let mut y = top + if at % 2 == 0 { 100 } else { 0 };
        for card in cards {
            places.push((card.id.clone(), [x, y]));
            y += size(workflow, card)[1] + 34;
            for data in under.get(card.id.as_str()).into_iter().flatten() {
                places.push((data.id.clone(), [x + UNDER[0], y]));
                y += size(workflow, data)[1] + UNDER[1];
            }
            y += 40;
        }
    }
    for (id, at) in places {
        if let Some(card) = workflow.card_mut(&id) {
            card.at = Some(at);
        }
    }
    // Groups and notes without a place go above the cards
    let mut x = 0;
    for card in &mut workflow.cards {
        if card.at.is_none() {
            card.at = Some([x, top - 200]);
            x += card.size.map_or(360, |[w, _]| w) + SPACE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::flow;

    fn at(workflow: &Workflow, id: &str) -> [i64; 2] {
        workflow.card(id).unwrap().at.unwrap()
    }

    /// Whether any two cards overlap, by the guessed sizes.
    fn apart(workflow: &Workflow) -> bool {
        let areas: Vec<_> = (workflow.cards.iter())
            .filter(|card| card.kind != "group")
            .map(|card| area(workflow, card).unwrap())
            .collect();
        let overlap = |a: &Area, b: &Area| {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        };
        (0..areas.len()).all(|i| areas[..i].iter().all(|other| !overlap(other, &areas[i])))
    }

    #[test]
    fn cards_line_up_in_the_order_they_run() {
        let mut made = flow("n:note c:command>r a:ask>t t:text>b,c b:logs>l l:log>c r:log");
        fill(&mut made);
        let x = |id: &str| at(&made, id)[0];
        assert_eq!(
            [x("a"), x("t"), x("b"), x("l"), x("c"), x("r")],
            [0, 90, 410, 500, 820, 910]
        );
        assert!(at(&made, "t")[1] > at(&made, "a")[1] + 60);
        assert!(at(&made, "n")[1] < at(&made, "b")[1]);
        assert!(apart(&made));
    }

    #[test]
    fn a_new_card_goes_beside_the_one_before_it() {
        let mut made = flow("a:ask>b,t b:logs t:text>c c:ask x:chat");
        for (id, place) in [("a", [100, 100]), ("b", [420, 100])] {
            made.card_mut(id).unwrap().at = Some(place);
        }
        fill(&mut made);
        assert_eq!(at(&made, "a"), [100, 100], "cards with a place stay");
        assert_eq!(at(&made, "b"), [420, 100]);
        assert_eq!(at(&made, "t")[0], 190, "below its step");
        assert!(at(&made, "c")[0] > at(&made, "t")[0] + 190);
        assert!(at(&made, "x")[0] == 100 && at(&made, "x")[1] > at(&made, "t")[1]);
        assert!(apart(&made));
    }

    #[test]
    fn cards_in_a_group_stay_there() {
        let mut made = flow("g:group a:logs>b b:command");
        made.cards[0].at = Some([0, 0]);
        made.cards[0].size = Some([400, 300]);
        made.cards[1].at = Some([50, 50]);
        made.cards[2].at = Some([50, 900]);
        tidy(&mut made);
        assert_eq!(at(&made, "a"), [50, 50]);
        assert_eq!(at(&made, "b"), [410, 360]);
    }

    #[test]
    fn the_closest_free_spot_wins() {
        let mut made = flow("a:text");
        made.cards[0].at = Some([0, 0]);
        let want = Area {
            x: 0,
            y: 0,
            w: 190,
            h: 60,
        };
        let [x, y] = free(&made, want);
        assert!(x == 0 && (80..=140).contains(&y), "{y}");
        assert_eq!(free(&made, Area { x: 500, ..want }), [500, 0]);
        made.cards[0].kind = "group".into();
        assert_eq!(free(&made, want), [0, 0], "groups hold cards");
    }

    #[test]
    fn cards_keep_a_space_around_them() {
        let one = Area {
            x: 0,
            y: 0,
            w: 100,
            h: 50,
        };
        for (x, y, touches) in [
            (123, 0, true),
            (124, 0, false),
            (-123, 0, true),
            (-124, 0, false),
            (0, 73, true),
            (0, 74, false),
            (0, -73, true),
            (0, -74, false),
        ] {
            let other = Area { x, y, ..one };
            assert_eq!(one.touches(&other), touches, "{x} {y}");
        }
    }

    #[test]
    fn a_card_is_in_a_group_when_its_middle_is() {
        let group = Area {
            x: 100,
            y: 200,
            w: 300,
            h: 200,
        };
        for (x, y, is_in) in [
            (50, 270, true),
            (49, 270, false),
            (349, 270, true),
            (350, 270, false),
            (200, 170, true),
            (200, 169, false),
            (200, 369, true),
            (200, 370, false),
        ] {
            let card = Area {
                x,
                y,
                w: 100,
                h: 60,
            };
            assert_eq!(group.middle_of(&card), is_in, "{x} {y}");
        }
    }

    #[test]
    fn it_goes_the_shortest_way_out() {
        let mut made = flow("a:text");
        made.cards[0].at = Some([0, 0]);
        let from = |x, y| {
            free(
                &made,
                Area {
                    x,
                    y,
                    w: 190,
                    h: 60,
                },
            )
        };
        assert_eq!(from(0, 0), [0, 120], "down");
        assert_eq!(from(180, 0), [220, 0], "right");
        assert_eq!(from(0, -70), [0, -110], "up");
        assert_eq!(from(-180, 0), [-220, 0], "left");
    }

    #[test]
    fn heights_add_up() {
        let mut made = flow("a:ask>t,u t:text>b u:text b:ask c:ask");
        let height = |made: &Workflow, id: &str| size(made, made.card(id).unwrap())[1];
        assert_eq!(height(&made, "c"), 46 + 20 + 28);
        assert_eq!(height(&made, "b"), 94 + (22 + 29) + 16, "one input");
        assert_eq!(height(&made, "a"), 94 + (22 + 2 * 29) + 16, "two outputs");
        made.cards[3].to = vec!["u".into()];
        assert_eq!(height(&made, "b"), 94 + 2 * (22 + 29) + 16, "one of each");
        assert_eq!(height(&made, "t"), 46 + 20);
        made.cards[1].description = "x".repeat(20);
        assert_eq!(height(&made, "t"), 46 + 20 + 2 * 18);
        made.cards[4].controls = vec!["Read-only".into(), "Keep a record".into()];
        assert_eq!(height(&made, "c"), 94 + 16 + 2 * 29);
        made.cards[4].description = "x".repeat(28);
        assert_eq!(height(&made, "c"), 94 + 16 + 2 * 29 + 2 * 18);
    }

    #[test]
    fn new_places_are_exact() {
        let mut made = flow("a:ask>b,t b:logs t:text>c c:ask x:chat");
        made.cards[0].at = Some([100, 100]);
        made.cards[1].at = Some([420, 100]);
        fill(&mut made);
        assert_eq!(at(&made, "t"), [190, 100 + 161 + 32]);
        assert_eq!(at(&made, "c"), [190 + 190 + 70, 293]);
        assert_eq!(at(&made, "x"), [100, 293 + 161 + 60]);

        let mut made = flow("a:ask>b b:ask t:text>u u:text");
        made.cards[0].at = Some([0, 0]);
        made.cards[2].at = Some([0, 900]);
        fill(&mut made);
        assert_eq!(at(&made, "b"), [250 + 70, 0], "a step goes to the right");
        assert_eq!(at(&made, "u"), [190 + 70, 900], "so does data after data");
    }

    #[test]
    fn columns_are_exact() {
        let mut made = flow("a:ask>t,u t:text>b u:text b:logs>d d:ask c:command n:note m:note");
        made.card_mut("n").unwrap().size = Some([100, 90]);
        fill(&mut made);
        let places = ["a", "t", "u", "c", "b", "d", "n", "m"].map(|id| at(&made, id));
        assert_eq!(
            places,
            [
                [0, 220],
                [90, 220 + 190 + 34],
                [90, 444 + 66 + 16],
                [0, 526 + 66 + 16 + 40],
                [410, 120],
                [820, 220],
                [0, -80],
                [124, -80],
            ]
        );
    }

    #[test]
    fn data_of_a_step_in_a_group_gets_a_column() {
        let mut made = flow("g:group a:ask>t t:text");
        made.cards[0].at = Some([0, 0]);
        made.cards[0].size = Some([400, 300]);
        made.cards[1].at = Some([50, 50]);
        tidy(&mut made);
        assert_eq!(at(&made, "a"), [50, 50]);
        assert_eq!(at(&made, "t"), [410, 360]);
    }

    #[test]
    fn a_card_grows_with_what_it_shows() {
        let made = flow("a:ask>t t:text>b b:ask c:ask n:note g:group");
        let height = |id: &str| size(&made, made.card(id).unwrap())[1];
        assert!(height("a") > height("c") && height("b") > height("c"));
        assert!(height("t") < height("c"));
        assert_eq!(size(&made, made.card("n").unwrap()), [200, 120]);
        assert_eq!(size(&made, made.card("g").unwrap()), [360, 260]);
        let mut long = made.clone();
        long.cards[3].description = "a word ".repeat(20);
        long.cards[3].controls = vec!["Read-only".into()];
        assert!(size(&long, &long.cards[3])[1] > height("c") + 80);
    }
}
