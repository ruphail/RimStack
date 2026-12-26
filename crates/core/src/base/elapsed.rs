use crate::base::sentence::Sentence;
use crate::say_n;

pub const MINUTE: u64 = 60;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;
pub const WEEK: u64 = 7 * DAY;
pub const MONTH: u64 = 30 * DAY;
pub const YEAR: u64 = 365 * DAY;

/// From hours on, a unit is said once two of it have passed: "47 hours ago", then "2 days ago".
const HOURS_FROM: u64 = HOUR;
const DAYS_FROM: u64 = 2 * DAY;
const MONTHS_FROM: u64 = 2 * MONTH;
const YEARS_FROM: u64 = 2 * YEAR;

/// The largest whole unit that fits, as the interface words it: "3 hours ago".
pub fn ago(seconds: u64) -> Sentence {
    let count = |unit: u64| (seconds / unit) as usize;
    if seconds < MINUTE {
        return Sentence::named("just now");
    }
    if seconds < HOURS_FROM {
        let n = count(MINUTE);
        return say_n!(n, "{} minute ago", "{} minutes ago", n);
    }
    if seconds < DAYS_FROM {
        let n = count(HOUR);
        return say_n!(n, "{} hour ago", "{} hours ago", n);
    }
    if seconds < MONTHS_FROM {
        let n = count(DAY);
        return say_n!(n, "{} day ago", "{} days ago", n);
    }
    if seconds < YEARS_FROM {
        let n = count(MONTH);
        return say_n!(n, "{} month ago", "{} months ago", n);
    }
    let n = count(YEAR);
    say_n!(n, "{} year ago", "{} years ago", n)
}

/// `ago` in as few letters, for a column too narrow for it: "3 hrs".
pub fn ago_short(seconds: u64) -> Sentence {
    let count = |unit: u64| (seconds / unit) as usize;
    if seconds < MINUTE {
        return Sentence::named("now");
    }
    if seconds < HOURS_FROM {
        let n = count(MINUTE);
        return say_n!(n, "{} minute", "{} minutes", n);
    }
    if seconds < DAYS_FROM {
        let n = count(HOUR);
        return say_n!(n, "{} hour", "{} hours", n);
    }
    if seconds < MONTHS_FROM {
        let n = count(DAY);
        return say_n!(n, "{} day", "{} days", n);
    }
    if seconds < YEARS_FROM {
        let n = count(MONTH);
        return say_n!(n, "{} month", "{} months", n);
    }
    let n = count(YEAR);
    say_n!(n, "{} year", "{} years", n)
}

/// As `ago_short`, its units cut to a few letters, for a column too narrow for their words.
pub fn ago_shortest(seconds: u64) -> Sentence {
    let count = |unit: u64| (seconds / unit) as usize;
    if (DAYS_FROM..MONTHS_FROM).contains(&seconds) || seconds < MINUTE {
        return ago_short(seconds);
    }
    if seconds < HOURS_FROM {
        let n = count(MINUTE);
        return say_n!(n, "{} min", "{} mins", n);
    }
    if seconds < DAYS_FROM {
        let n = count(HOUR);
        return say_n!(n, "{} hr", "{} hrs", n);
    }
    if seconds < YEARS_FROM {
        let n = count(MONTH);
        return say_n!(n, "{} mo", "{} mos", n);
    }
    let n = count(YEAR);
    say_n!(n, "{} yr", "{} yrs", n)
}

const UNIT_ENDS: [u64; 5] = [HOURS_FROM, DAYS_FROM, MONTHS_FROM, YEARS_FROM, 100 * YEAR];

/// The longest `ago` says in each unit, years at two digits: what a column of them is measured by.
pub fn longest() -> [Sentence; 5] {
    UNIT_ENDS.map(|until| ago(until - 1))
}

/// As `longest`, of `ago_short`.
pub fn longest_short() -> [Sentence; 5] {
    UNIT_ENDS.map(|until| ago_short(until - 1))
}

/// As `longest`, of `ago_shortest`.
pub fn longest_shortest() -> [Sentence; 5] {
    UNIT_ENDS.map(|until| ago_shortest(until - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_grows_with_the_time() {
        let english = |seconds| ago(seconds).to_string();
        assert_eq!(english(10), "just now");
        assert_eq!(english(60), "1 minute ago");
        assert_eq!(english(2 * HOUR), "2 hours ago");
        assert_eq!(english(3 * DAY), "3 days ago");
        assert_eq!(english(90 * DAY), "3 months ago");
        assert_eq!(english(800 * DAY), "2 years ago");
    }

    #[test]
    fn the_short_form_keeps_the_unit_and_count() {
        let english = |seconds| ago_short(seconds).to_string();
        assert_eq!(english(10), "now");
        assert_eq!(english(60), "1 minute");
        assert_eq!(english(2 * HOUR), "2 hours");
        assert_eq!(english(3 * DAY), "3 days");
        assert_eq!(english(90 * DAY), "3 months");
        assert_eq!(english(800 * DAY), "2 years");
        let letters = |seconds| ago_shortest(seconds).to_string();
        assert_eq!(letters(10), "now");
        assert_eq!(letters(60), "1 min");
        assert_eq!(letters(2 * HOUR), "2 hrs");
        assert_eq!(letters(3 * DAY), "3 days");
        assert_eq!(letters(90 * DAY), "3 mos");
        assert_eq!(letters(800 * DAY), "2 yrs");
    }

    #[test]
    fn the_longest_of_each_unit_is_the_last_before_the_next() {
        let said: Vec<String> = longest().iter().map(ToString::to_string).collect();
        assert_eq!(
            said,
            [
                "59 minutes ago",
                "47 hours ago",
                "59 days ago",
                "24 months ago",
                "99 years ago"
            ]
        );
    }
}
