use sha2::{Digest, Sha256};

use crate::model::ChangeId;

pub fn normalise(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn change_id(kind: &str, key: &str, base_text: &str, head_text: &str) -> ChangeId {
    let mut h = Sha256::new();
    h.update(kind.as_bytes());
    h.update([0]);
    h.update(key.as_bytes());
    h.update([0]);
    h.update(normalise(base_text).as_bytes());
    h.update([0]);
    h.update(normalise(head_text).as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_ignores_whitespace_amounts() {
        assert_eq!(normalise("a  b\n\tc"), "a b c");
        assert_eq!(
            change_id("method", "k", "a  b", "c"),
            change_id("method", "k", "a b", " c ")
        );
    }

    #[test]
    fn id_depends_on_every_part() {
        let a = change_id("method", "k", "x", "y");
        assert_ne!(a, change_id("hunk", "k", "x", "y"));
        assert_ne!(a, change_id("method", "j", "x", "y"));
        assert_ne!(a, change_id("method", "k", "z", "y"));
        assert_ne!(a, change_id("method", "k", "x", "z"));
        assert_eq!(a.len(), 64);
    }
}
