//! [`Name`]: a cheap, `Copy` name for components, layout nodes, theme keys, actions and layout
//! algorithms.
//!
//! A `Name` wraps a `&'static str`. Names built at runtime (from config files or `String`s) are
//! interned once and then live for the rest of the program, so comparing, hashing and copying
//! them never allocates. Use [`Name::from_static`] for compile-time constants.
//!
//! Not to be confused with [`egui::Id`], egui's hash-based widget id. A `Name` is hashable, so it
//! can be used as an egui id salt (`ui.push_id(name, ...)`, `UiBuilder::id_salt(name)`).

use std::borrow::Borrow;
use std::collections::HashSet;
use std::fmt;
use std::sync::{LazyLock, Mutex, PoisonError};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Every runtime-created name string, so each distinct name is leaked only once.
static INTERNED: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Default::default);

/// A `Copy` name. Equality, ordering and hashing use the string contents.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(&'static str);

impl Name {
    /// The empty name (also the `Default`).
    pub const EMPTY: Name = Name("");

    /// A name from a string literal. Usable in `const` items.
    pub const fn from_static(name: &'static str) -> Self {
        Name(name)
    }

    /// A name from any string. The first use of a name stores it for the rest of the program.
    pub fn new(name: &str) -> Self {
        let mut set = INTERNED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&existing) = set.get(name) {
            return Name(existing);
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        set.insert(leaked);
        Name(leaked)
    }

    /// The name as a string slice.
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    /// Whether this is the empty name.
    pub const fn is_empty(self) -> bool {
        self.0.is_empty()
    }
}

impl Default for Name {
    fn default() -> Self {
        Name::EMPTY
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Name({:?})", self.0)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl From<&str> for Name {
    fn from(name: &str) -> Self {
        Name::new(name)
    }
}

impl From<&String> for Name {
    fn from(name: &String) -> Self {
        Name::new(name)
    }
}

impl From<String> for Name {
    fn from(name: String) -> Self {
        Name::new(&name)
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        self.0
    }
}

/// Lets maps keyed by `Name` be queried with a plain `&str`.
impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        self.0
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Serialize for Name {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|name| Name::new(&name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn runtime_and_static_names_are_equal() {
        const SIDEBAR: Name = Name::from_static("sidebar");
        let runtime = Name::new(&String::from("sidebar"));
        assert_eq!(SIDEBAR, runtime);
        assert_eq!(runtime, "sidebar");
    }

    #[test]
    fn interning_reuses_the_same_allocation() {
        let a = Name::new("interned-once");
        let owned = String::from("interned-once");
        let b = Name::new(&owned);
        assert!(std::ptr::eq(a.as_str(), b.as_str()));
    }

    #[test]
    fn maps_can_be_queried_with_str() {
        let mut map = HashMap::new();
        map.insert(Name::new("key"), 1);
        assert_eq!(map.get("key"), Some(&1));
    }
}
