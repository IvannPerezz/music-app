//! `localeCompare` con el idioma del sistema (es-ES en el PC de Iván, como el ICU de Electron).

use std::cmp::Ordering;
use std::sync::OnceLock;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
use icu_locale_core::locale;

fn build(numeric: bool, strength: Option<Strength>) -> Option<CollatorBorrowed<'static>> {
    let mut prefs = CollatorPreferences::from(&locale!("es-ES"));
    if numeric {
        prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    }
    let mut opts = CollatorOptions::default();
    opts.strength = strength;
    Collator::try_new(prefs, opts).ok()
}

/// `a.localeCompare(b)`.
pub fn compare(a: &str, b: &str) -> Ordering {
    static C: OnceLock<Option<CollatorBorrowed<'static>>> = OnceLock::new();
    match C.get_or_init(|| build(false, None)) {
        Some(c) => c.compare(a, b),
        None => a.cmp(b),
    }
}

/// `a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' })`.
pub fn compare_numeric_base(a: &str, b: &str) -> Ordering {
    static C: OnceLock<Option<CollatorBorrowed<'static>>> = OnceLock::new();
    match C.get_or_init(|| build(true, Some(Strength::Primary))) {
        Some(c) => c.compare(a, b),
        None => a.cmp(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_order() {
        assert_eq!(compare("Ñu", "Nz"), Ordering::Greater);
        assert_eq!(compare("ángel", "Ángel"), Ordering::Less);
        assert_eq!(compare("álbum", "azul"), Ordering::Less);
        assert_eq!(
            compare_numeric_base("Grabación 2", "Grabación 10"),
            Ordering::Less
        );
        assert_eq!(compare_numeric_base("ángel", "Ángel"), Ordering::Equal);
    }
}
