//! The words of each language are data: another language is another file in lang/, see docs/translating.md. In a list,
//! `word*` is how a word begins and `one+other` asks for both.

use serde::Deserialize;
use std::sync::LazyLock;

/// What people call a thing: device kinds (`?` only if there is none of the others), the words for them, and the one the
/// answer uses.
type Named = (Vec<&'static str>, &'static str, &'static str);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    pub code: &'static str,
    /// What a word may end in without being another one: "kitchen's", "кухню".
    pub endings: &'static str,
    /// 21,5 rather than 21.5.
    pub comma: bool,
    /// "twenty and a half"
    pub and_a_half: Vec<&'static str>,
    /// "Twenty one point five": what stands before the tenths, and what has to follow them where those words may also mean something else.
    pub point: Vec<(&'static str, &'static str)>,
    // What to do.
    pub on: &'static str,
    pub off: &'static str,
    pub open: &'static str,
    pub close: &'static str,
    pub lock: &'static str,
    pub unlock: &'static str,
    pub start: &'static str,
    pub stop: &'static str,
    pub pause: &'static str,
    pub dock: &'static str,
    pub set: &'static str,
    /// Behind it a word of `set` is a thing: "the heat". Empty where no such word is both.
    pub article: &'static str,
    pub more: &'static str,
    pub less: &'static str,
    /// What hangs goes all the way there.
    pub up: &'static str,
    pub down: &'static str,
    /// Comparatives say both what is meant and which way.
    pub brighter: &'static str,
    pub dimmer: &'static str,
    pub warmer: &'static str,
    pub cooler: &'static str,
    pub louder: &'static str,
    pub quieter: &'static str,
    // What is said about the room rather than ordered.
    pub dark: &'static str,
    pub glaring: &'static str,
    pub cold: &'static str,
    pub hot: &'static str,
    pub leaving: &'static str,
    pub night: &'static str,
    /// "Good morning, open the blinds": at the beginning it says nothing about when.
    pub greeting: &'static str,
    /// "Turn it off right now", "thanks": everything is done at once anyway.
    pub now: &'static str,
    /// "Turn it back on": the first of the two says nothing.
    pub again: &'static str,
    /// What a number ends with that says which one: "2nd". With a hyphen where it counts only behind one.
    pub ordinal: &'static str,
    // Quantities.
    pub brightness: &'static str,
    pub volume: &'static str,
    pub warmth: &'static str,
    pub humidity: &'static str,
    pub co2: &'static str,
    pub air: &'static str,
    /// "Minus 18"
    pub minus: &'static str,
    pub power: &'static str,
    /// What something draws now, whatever else the sentence says.
    pub watts: &'static str,
    pub this: &'static str,
    pub water: &'static str,
    pub gas: &'static str,
    /// Whose tap it is, also as in "gas valve".
    pub piped: &'static str,
    /// What only the electric meter counts; `power` may be about gas as well.
    pub electricity: &'static str,
    /// Asks for what was used, not for what is used right now.
    pub spent: &'static str,
    /// Words, the range of the report, how many of them ago the calendar period was (null: the stretch up to now), and what the answer
    /// calls it. The last one is meant when none is named.
    pub periods: Vec<(&'static str, &'static str, Option<u32>, &'static str)>,
    /// "In the last 24 hours"
    pub hours: &'static str,
    /// Units that are written in another way.
    pub units: Vec<(&'static str, &'static str)>,
    pub percent: &'static str,
    pub degrees: &'static str,
    pub fahrenheit: &'static str,
    pub to: &'static str,
    pub half: &'static str,
    /// All of those of a moment ago, and not one of them.
    pub them: &'static str,
    /// "Open the blinds a little"
    pub little: &'static str,
    pub full: &'static str,
    pub least: &'static str,
    // Whom and where.
    pub all: &'static str,
    pub here: &'static str,
    /// The room and the floor that are open, two words each. The second is only taken for it where no other room is named.
    pub this_room: &'static str,
    pub the_room: &'static str,
    pub this_floor: &'static str,
    /// "In" and the like: what follows is a place, even if a thing is called so too.
    pub within: &'static str,
    /// Who lives here: "how much are we using?"
    pub us: &'static str,
    /// Only water is counted so: "how many litres".
    pub litres: &'static str,
    /// Gas, too.
    pub cubic: &'static str,
    /// Begins what says more about a thing: "the lights that are on".
    pub that_is: &'static str,
    /// The whole home, not the room of a moment ago.
    pub home: &'static str,
    pub outside: &'static str,
    /// "Inside and outside"
    pub inside: &'static str,
    pub it: &'static str,
    pub floor: &'static str,
    pub except: &'static str,
    pub and: &'static str,
    // How it is said.
    pub ask: &'static str,
    /// Asks which things there are, and not about one of them.
    pub what: &'static str,
    pub who: &'static str,
    pub r#where: &'static str,
    /// Asks how long something will still take.
    pub time_left: &'static str,
    /// How things are, not what to do: "закрыта", "locked".
    pub state: &'static str,
    /// Asks for what is running.
    pub state_on: &'static str,
    /// Orders that are also written like a state: "the blinds are open".
    pub state_too: &'static str,
    pub not: &'static str,
    pub later: &'static str,
    /// Two words side by side that are a time, but not in the name of a thing: "every night", "turn off every night light".
    pub nightly: &'static str,
    /// The weather is asked for the next day, or for one nobody forecasts here.
    pub tomorrow: &'static str,
    pub other_days: &'static str,
    /// How minutes and hours are written behind a number: "in 10 min".
    pub short_times: &'static str,
    /// Only right behind the number.
    pub shortest_times: &'static str,
    /// Stands before the hour: "at 7".
    /// "Turn it off at 7"
    pub at: &'static str,
    /// "Leave it on till 7", but "dim it to 7" where a language has one word for both.
    pub till: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
    pub help: &'static str,
    pub scene: &'static str,
    /// Mean nothing by themselves, neither in a sentence nor in a name.
    pub filler: &'static str,
    pub modes: Vec<(&'static str, &'static str)>,
    /// What a lamp is told, and the words for it.
    pub colors: Vec<(&'static str, &'static str)>,
    pub kinds: Vec<Named>,
    /// The word for any room.
    pub room: &'static str,
    pub rooms: Vec<(&'static str, &'static str)>,
    pub numbers: Vec<(&'static str, u32)>,
    pub say: Say,
}

/// Answers. `{}` is filled in.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    pub on: &'static str,
    pub off: &'static str,
    pub open: &'static str,
    pub close: &'static str,
    pub lock: &'static str,
    pub unlock: &'static str,
    pub start: &'static str,
    pub stop: &'static str,
    pub pause: &'static str,
    pub dock: &'static str,
    pub set: &'static str,
    pub change: &'static str,
    pub everywhere: &'static str,
    pub outside: &'static str,
    pub more: &'static str,
    pub r#where: &'static str,
    pub which: &'static str,
    pub sure: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
    pub left: &'static str,
    pub nothing_there: &'static str,
    pub whole_home: &'static str,
    pub cannot: &'static str,
    pub already: &'static str,
    pub ran: &'static str,
    pub failed: &'static str,
    pub later: &'static str,
    pub lost: &'static str,
    pub examples: Vec<&'static str>,
    pub help: &'static str,
    pub is_on: &'static str,
    pub all_off: &'static str,
    pub all_on: &'static str,
    pub is_open: &'static str,
    pub all_shut: &'static str,
    pub alarm: &'static str,
    pub calm: &'static str,
    pub moves: &'static str,
    pub state: [&'static str; 6],
    /// A battery: one way and the other.
    pub charges: [&'static str; 2],
    pub no_reading: &'static str,
    pub home: &'static str,
    pub nobody: &'static str,
    pub now: &'static str,
    pub forecast: &'static str,
    pub forecast_tomorrow: &'static str,
    pub only_tomorrow: &'static str,
    pub only_now: &'static str,
    pub only_periods: &'static str,
    pub left_for: &'static str,
    pub hours: &'static str,
    pub minutes: &'static str,
    pub busy: &'static str,
    pub finished: &'static str,
    pub idle: &'static str,
    pub unreachable: &'static str,
}

#[derive(rust_embed::RustEmbed)]
#[folder = "src/assistant/lang"]
struct Files;

/// Every file in lang/, English last: it is what remains when nothing else fits.
pub static ALL: LazyLock<Vec<Words>> = LazyLock::new(|| {
    let mut all: Vec<Words> = Files::iter()
        .filter_map(|name| {
            let text: &'static str = String::from_utf8(Files::get(&name)?.data.into_owned()).ok()?.leak();
            serde_json::from_str(text).inspect_err(|e| tracing::error!("{name} cannot be used: {e}")).ok()
        })
        .collect();
    all.sort_by_key(|w| (w.code == "en", w.code));
    all
});
/// All of them, the longest first.
pub static ENDINGS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut all: Vec<&str> = ALL.iter().flat_map(|w| w.endings.split(' ')).collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.chars().count()));
    all
});

/// Is this word in the list?
pub fn hits(list: &str, word: &str) -> bool {
    list.split(' ').any(|p| is(p, word))
}
fn is(pattern: &str, word: &str) -> bool {
    pattern.strip_suffix('*').map_or(pattern == word, |start| word.starts_with(start))
}
/// Where two words stand one right after the other, as "this+room" says it.
pub fn pair(list: &str, words: &[String]) -> Option<[usize; 2]> {
    let pairs: Vec<_> = list.split(' ').filter_map(|p| p.split_once('+')).collect();
    (1..words.len()).find(|i| pairs.iter().any(|(a, b)| is(a, &words[i - 1]) && is(b, &words[*i]))).map(|i| [i - 1, i])
}
/// The places of the words that fit the list, for the first entry that fits completely.
pub fn find(list: &str, words: &[String]) -> Option<Vec<usize>> {
    list.split(' ').find_map(|entry| entry.split('+').map(|p| words.iter().position(|w| is(p, w))).collect())
}
