//! Time buckets (lifted from telemetry-ui `rbx.rs`: `Gran`, `bucket_edges`, `bucket_label`).
use jiff::{Timestamp, ToSpan, tz::TimeZone};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gran {
    Auto,
    Hour,
    Day,
    Week,
}

impl Gran {
    pub const LIST: [Gran; 4] = [Gran::Auto, Gran::Hour, Gran::Day, Gran::Week];
    pub fn label(self) -> &'static str {
        match self {
            Gran::Auto => "Auto",
            Gran::Hour => "Hour",
            Gran::Day => "Day",
            Gran::Week => "Week",
        }
    }
    pub fn nominal_secs(self) -> i64 {
        match self {
            Gran::Hour => 3600,
            Gran::Week => 7 * 86_400,
            _ => 86_400,
        }
    }

    pub fn resolve(self, from: i64, to: i64) -> Gran {
        let span = (to - from).max(1);
        let g = match self {
            Gran::Auto if span <= 3 * 86_400 => Gran::Hour,
            Gran::Auto if span <= 180 * 86_400 => Gran::Day,
            Gran::Auto => Gran::Week,
            g => g,
        };
        // Never more than ~3000 buckets.
        match g {
            Gran::Hour if span / 3600 > 3000 => Gran::Day,
            Gran::Day if span / 86_400 > 3000 => Gran::Week,
            g => g,
        }
    }
}

/// Bucket edges covering [from, to) aligned to the time zone's hours/days/Mondays.
pub fn bucket_edges(from: i64, to: i64, gran: Gran, tz: &TimeZone) -> Vec<i64> {
    let gran = gran.resolve(from, to);
    let Ok(t0) = Timestamp::from_second(from) else {
        return vec![from, to];
    };
    let z = t0.to_zoned(tz.clone());
    let start = match gran {
        Gran::Hour => z
            .with()
            .minute(0)
            .second(0)
            .subsec_nanosecond(0)
            .build()
            .ok(),
        Gran::Day => z.start_of_day().ok(),
        _ => z.start_of_day().ok().and_then(|d| {
            let back = d.weekday().to_monday_zero_offset() as i64;
            d.checked_sub(back.days()).ok()
        }),
    };
    let Some(mut cur) = start else {
        return vec![from, to];
    };
    let mut edges = vec![from];
    loop {
        let next = match gran {
            Gran::Hour => cur.checked_add(1.hour()),
            Gran::Day => cur.checked_add(1.day()),
            _ => cur.checked_add(1.week()),
        };
        let Ok(next) = next else { break };
        let t = next.timestamp().as_second();
        if t >= to {
            break;
        }
        if t > from {
            edges.push(t);
        }
        cur = next;
        if edges.len() > 5000 {
            break;
        }
    }
    edges.push(to);
    edges
}

pub fn bucket_label(start: i64, gran: Gran, tz: &TimeZone) -> String {
    let Ok(t) = Timestamp::from_second(start) else {
        return String::new();
    };
    let z = t.to_zoned(tz.clone());
    match gran {
        Gran::Hour => z.strftime("%m-%d %H:00").to_string(),
        Gran::Week => z.strftime("wk %Y-%m-%d").to_string(),
        _ => z.strftime("%Y-%m-%d").to_string(),
    }
}
