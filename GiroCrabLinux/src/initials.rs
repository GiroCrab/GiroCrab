//! SidebarDensity.swift › initials(of:) (#884): the owner initials of an account row. In Rust so the
//! letter test is Unicode's (`Character.isLetter` ≙ `char::is_alphabetic`), which the QML engine
//! lacks (no `\p{L}`): digits of any script stay out, caseless and supplementary letters stay in.

/// `owner.split(separator: ",", maxSplits: 1)`: Swift omits empty pieces, and they do not count
/// towards `maxSplits` (",a,b" → ["a", "b"], "a,,b" → ["a", ",b"]).
fn split_first_comma(owner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, c) in owner.char_indices() {
        if c != ',' {
            continue;
        }
        if i > start {
            parts.push(&owner[start..i]);
            start = i + 1;
            break;
        }
        start = i + 1;
    }
    if start < owner.len() {
        parts.push(&owner[start..]);
    }
    parts
}

/// First and last name ("Erika Mustermann" → "EM"). Skips titles and other abbreviations ("Dr."),
/// words without a leading letter ("&") and reads "Mustermann, Erika" as "Erika Mustermann" (a
/// comma between two single words only). One word gives one initial.
pub fn owner_initials(owner: &str) -> String {
    let parts = split_first_comma(owner);
    let single_words = parts.len() == 2 && parts.iter().all(|p| p.split_whitespace().count() == 1);
    let ordered = if single_words {
        format!("{} {}", parts[1], parts[0])
    } else {
        owner.to_string()
    };
    let words: Vec<&str> = ordered
        .split_whitespace()
        .filter(|w| w.chars().next().is_some_and(char::is_alphabetic) && !w.ends_with('.'))
        .collect();
    let initial = |w: &str| w.chars().next().map(String::from).unwrap_or_default();
    match words.as_slice() {
        [] => String::new(),
        [only] => initial(only).to_uppercase(),
        [first, .., last] => (initial(first) + &initial(last)).to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of SidebarDensityTests plus scripts without case.
    #[test]
    fn initials_like_the_mac() {
        assert_eq!(owner_initials("Erika Mustermann"), "EM");
        assert_eq!(
            owner_initials("erika maria mustermann"),
            "EM",
            "first and last word"
        );
        assert_eq!(owner_initials("Erika"), "E");
        assert_eq!(owner_initials("Mustermann, Erika"), "EM", "comma swap");
        assert_eq!(
            owner_initials("Mustermann GmbH, Berlin"),
            "MB",
            "no swap: two words before the comma"
        );
        assert_eq!(owner_initials("Dr. Erika Muster"), "EM", "title skipped");
        assert_eq!(owner_initials("Erika & Co"), "EC", "& skipped");
        assert_eq!(owner_initials("& Co"), "C");
        assert_eq!(owner_initials("王 小明"), "王小", "CJK");
        assert_eq!(owner_initials("محمد علي"), "مع", "Arabic");
        assert_eq!(
            owner_initials("محمد ١"),
            "م",
            "Arabic-Indic digit is no letter"
        );
        assert_eq!(
            owner_initials("𠀀 小明"),
            "𠀀小",
            "supplementary CJK letter"
        );
        assert_eq!(owner_initials("Ömer Çelik"), "ÖÇ");
        assert_eq!(owner_initials("2 Erika"), "E", "digit skipped");
        assert_eq!(owner_initials(""), "");
        assert_eq!(owner_initials("  "), "");
        assert_eq!(owner_initials("Dr."), "");
    }

    #[test]
    fn comma_split_like_swift() {
        assert_eq!(split_first_comma("a,b,c"), ["a", "b,c"]);
        assert_eq!(split_first_comma(",a,b"), ["a", "b"]);
        assert_eq!(split_first_comma("a,,b"), ["a", ",b"]);
        assert_eq!(split_first_comma("a,"), ["a"]);
        assert_eq!(split_first_comma("abc"), ["abc"]);
        assert!(split_first_comma("").is_empty());
    }
}
