//! Release numbers as VERSION writes them: `1.5.1` or `1.6.0-beta.2`, a beta before its stable release.

use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    numbers: Vec<u32>,
    beta: Option<u32>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let (numbers, beta) = match text.trim().split_once('-') {
            Some((n, rest)) => (n, Some(rest.strip_prefix("beta.")?.parse().ok()?)),
            None => (text.trim(), None),
        };
        let mut numbers: Vec<u32> = numbers.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        Some(Version { numbers, beta })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers.cmp(&other.numbers).then_with(|| match (self.beta, other.beta) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        })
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
    fn orders_releases() {
        let v = |t: &str| Version::parse(t).unwrap();
        assert!(v("1.5.1") < v("1.5.10") && v("1.5.10") < v("1.6"));
        assert!(v("1.6.0-beta.2") < v("1.6.0") && v("1.6.0-beta.2") > v("1.6.0-beta.1") && v("1.6.0-beta.1") > v("1.5.9"));
        assert_eq!(v("1.6"), v("1.6.0"));
        assert!(Version::parse("1.6.x").is_none() && Version::parse("1.6.0-rc1").is_none());
    }
}
