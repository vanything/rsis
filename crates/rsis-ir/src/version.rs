use std::fmt;
use std::str::FromStr;

use serde::de::{Deserializer, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::error::RsisError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub [u32; 4]);

impl Version {
    pub const fn new(major: u32, minor: u32, patch: u32, build: u32) -> Self {
        Self([major, minor, patch, build])
    }

    pub fn parse(text: &str) -> Result<Self, RsisError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(RsisError::Config("version must not be empty".into()));
        }
        let segments: Vec<&str> = text.split('.').collect();
        if segments.len() > 4 {
            return Err(RsisError::Config(format!(
                "version '{text}' has more than 4 numeric parts"
            )));
        }
        let mut parts = [0u32; 4];
        for (index, segment) in segments.iter().enumerate() {
            parts[index] = segment.parse::<u32>().map_err(|_| {
                RsisError::Config(format!("version segment '{segment}' is not a number"))
            })?;
        }
        Ok(Self(parts))
    }

    pub fn as_str(&self) -> String {
        self.to_string()
    }
}

impl FromStr for Version {
    type Err = RsisError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let build = self.0[3];
        if build != 0 {
            write!(f, "{}.{}.{}.{}", self.0[0], self.0[1], self.0[2], build)
        } else {
            write!(f, "{}.{}.{}", self.0[0], self.0[1], self.0[2])
        }
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct VersionVisitor;
        impl<'de> Visitor<'de> for VersionVisitor {
            type Value = Version;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a version string like \"1.2.3.4\"")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Version, E> {
                Version::parse(value).map_err(|e| E::custom(e.to_string()))
            }
        }
        deserializer.deserialize_str(VersionVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_and_full_forms() {
        assert_eq!(Version::parse("1").unwrap(), Version::new(1, 0, 0, 0));
        assert_eq!(Version::parse("1.2").unwrap(), Version::new(1, 2, 0, 0));
        assert_eq!(Version::parse("1.2.3").unwrap(), Version::new(1, 2, 3, 0));
        assert_eq!(Version::parse("1.2.3.4").unwrap(), Version::new(1, 2, 3, 4));
    }

    #[test]
    fn rejects_malformed_versions() {
        assert!(Version::parse("").is_err());
        assert!(Version::parse("1.x").is_err());
        assert!(Version::parse("1.2.3.4.5").is_err());
        assert!(Version::parse("-1").is_err());
        assert!(Version::parse("99999999999").is_err());
    }

    #[test]
    fn compares_numerically_not_lexicographically() {
        let a = Version::parse("1.2.10").unwrap();
        let b = Version::parse("1.2.9").unwrap();
        assert!(b < a);
        let c = Version::parse("1.2.3.1").unwrap();
        let d = Version::parse("1.2.3").unwrap();
        assert!(d < c);
        assert_eq!(
            Version::parse("1.0").unwrap(),
            Version::parse("1.0.0.0").unwrap()
        );
    }

    #[test]
    fn displays_compact_form() {
        assert_eq!(Version::new(1, 2, 3, 0).to_string(), "1.2.3");
        assert_eq!(Version::new(0, 0, 0, 0).to_string(), "0.0.0");
        assert_eq!(Version::new(1, 0, 0, 7).to_string(), "1.0.0.7");
        assert_eq!(Version::new(1, 0, 0, 0).to_string(), "1.0.0");
    }
}
