//! Which data a front end hides in bug report pictures and in privacy mode (#3760).
//! The core decides how private a kind of data is, each front end how it covers it.

/// A kind of data a view shows. Text that is not listed here (names of people and accounts,
/// IBANs, purposes, notes) is [`PrivacyLevel::Personal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ShownData {
    TagName,
    CategoryName,
    /// A group of accounts.
    GroupName,
    SecurityName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PrivacyLevel {
    /// Always hidden.
    Personal,
    /// Hidden only on request: it helps to find a bug and says nothing about a person.
    Label,
}

/// How private `data` is.
pub fn privacy_level(data: ShownData) -> PrivacyLevel {
    match data {
        // often names a person ("Sohn"), and nothing tells that from "Urlaub" (#228)
        ShownData::TagName => PrivacyLevel::Personal,
        ShownData::CategoryName | ShownData::GroupName | ShownData::SecurityName => {
            PrivacyLevel::Label
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_names_are_personal_unlike_category_names() {
        assert_eq!(privacy_level(ShownData::TagName), PrivacyLevel::Personal);
        assert_eq!(privacy_level(ShownData::CategoryName), PrivacyLevel::Label);
    }
}
