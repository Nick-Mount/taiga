//! Versions, like 0.8.0, or 0.8.0-rc.1 for a release candidate, which comes before that.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Version {
    pub numbers: [u32; 3],
    pub candidate: Option<u32>,
}

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (numbers, candidate) = match text.split_once("-rc.") {
            Some((numbers, candidate)) => (numbers, Some(number(candidate)?)),
            None => (text, None),
        };
        let numbers: Vec<_> = numbers.split('.').map(number).collect::<Result<_, _>>()?;
        Ok(Self { numbers: numbers.try_into().map_err(|_| ())?, candidate })
    }
}

/// Only as it's written: versions are the names of folders, so each has only one way to be written.
fn number(text: &str) -> Result<u32, ()> {
    text.parse().ok().filter(|number: &u32| number.to_string() == text).ok_or(())
}

impl fmt::Display for Version {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c] = self.numbers;
        write!(to, "{a}.{b}.{c}")?;
        self.candidate.map_or(Ok(()), |candidate| write!(to, "-rc.{candidate}"))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |v: &Self| (v.numbers, v.candidate.unwrap_or(u32::MAX));
        key(self).cmp(&key(other))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_come_before_their_release() {
        let all = ["0.7.0", "0.8.0-rc.2", "0.8.0-rc.10", "0.8.0", "0.10.0"].map(|v| v.parse::<Version>().unwrap());
        assert!(all.is_sorted());
        assert_eq!(all[2].to_string(), "0.8.0-rc.10");
    }

    #[test]
    fn nothing_else_is_a_version() {
        for text in ["", "1", "1.2", "1.2.3.4", "01.2.3", "+1.2.3", "1.2.3-rc", "1.2.3-rc.", "../1.2.3", "dev-1a2b3c4d"]
        {
            assert!(text.parse::<Version>().is_err(), "{text}");
        }
    }
}
