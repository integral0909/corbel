//! Named character references.
//!
//! This is a subset of the full WHATWG table: Latin-1, the HTML 4 symbol and
//! Greek sets, and a few common HTML5 additions. Latin-1 names and the basic
//! markup escapes may appear without a trailing semicolon, as in browsers.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Latin-1 names for U+00A0 to U+00FF, in code point order.
const LATIN1: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

const GREEK_UPPER: [&str; 25] = [
    "Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta", "Theta", "Iota", "Kappa",
    "Lambda", "Mu", "Nu", "Xi", "Omicron", "Pi", "Rho", "", "Sigma", "Tau", "Upsilon", "Phi",
    "Chi", "Psi", "Omega",
];

const GREEK_LOWER: [&str; 25] = [
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "omicron", "pi", "rho", "sigmaf", "sigma", "tau", "upsilon", "phi",
    "chi", "psi", "omega",
];

/// Other named references (all require a semicolon).
const OTHER: &[(&str, u32)] = &[
    ("apos", 0x27),
    ("Tab", 0x09),
    ("NewLine", 0x0A),
    ("excl", 0x21),
    ("num", 0x23),
    ("dollar", 0x24),
    ("percnt", 0x25),
    ("lpar", 0x28),
    ("rpar", 0x29),
    ("ast", 0x2A),
    ("plus", 0x2B),
    ("comma", 0x2C),
    ("period", 0x2E),
    ("sol", 0x2F),
    ("colon", 0x3A),
    ("semi", 0x3B),
    ("equals", 0x3D),
    ("quest", 0x3F),
    ("commat", 0x40),
    ("lsqb", 0x5B),
    ("lbrack", 0x5B),
    ("bsol", 0x5C),
    ("rsqb", 0x5D),
    ("rbrack", 0x5D),
    ("Hat", 0x5E),
    ("lowbar", 0x5F),
    ("grave", 0x60),
    ("lcub", 0x7B),
    ("lbrace", 0x7B),
    ("verbar", 0x7C),
    ("vert", 0x7C),
    ("rcub", 0x7D),
    ("rbrace", 0x7D),
    ("OElig", 0x152),
    ("oelig", 0x153),
    ("Scaron", 0x160),
    ("scaron", 0x161),
    ("Yuml", 0x178),
    ("fnof", 0x192),
    ("circ", 0x2C6),
    ("tilde", 0x2DC),
    ("thetasym", 0x3D1),
    ("upsih", 0x3D2),
    ("piv", 0x3D6),
    ("ensp", 0x2002),
    ("emsp", 0x2003),
    ("thinsp", 0x2009),
    ("zwnj", 0x200C),
    ("zwj", 0x200D),
    ("lrm", 0x200E),
    ("rlm", 0x200F),
    ("ndash", 0x2013),
    ("mdash", 0x2014),
    ("horbar", 0x2015),
    ("lsquo", 0x2018),
    ("rsquo", 0x2019),
    ("sbquo", 0x201A),
    ("ldquo", 0x201C),
    ("rdquo", 0x201D),
    ("bdquo", 0x201E),
    ("dagger", 0x2020),
    ("Dagger", 0x2021),
    ("bull", 0x2022),
    ("bullet", 0x2022),
    ("hellip", 0x2026),
    ("mldr", 0x2026),
    ("permil", 0x2030),
    ("prime", 0x2032),
    ("Prime", 0x2033),
    ("lsaquo", 0x2039),
    ("rsaquo", 0x203A),
    ("oline", 0x203E),
    ("frasl", 0x2044),
    ("euro", 0x20AC),
    ("image", 0x2111),
    ("weierp", 0x2118),
    ("real", 0x211C),
    ("trade", 0x2122),
    ("TRADE", 0x2122),
    ("alefsym", 0x2135),
    ("larr", 0x2190),
    ("uarr", 0x2191),
    ("rarr", 0x2192),
    ("darr", 0x2193),
    ("harr", 0x2194),
    ("crarr", 0x21B5),
    ("lArr", 0x21D0),
    ("uArr", 0x21D1),
    ("rArr", 0x21D2),
    ("dArr", 0x21D3),
    ("hArr", 0x21D4),
    ("forall", 0x2200),
    ("part", 0x2202),
    ("exist", 0x2203),
    ("empty", 0x2205),
    ("nabla", 0x2207),
    ("isin", 0x2208),
    ("notin", 0x2209),
    ("ni", 0x220B),
    ("prod", 0x220F),
    ("sum", 0x2211),
    ("minus", 0x2212),
    ("lowast", 0x2217),
    ("radic", 0x221A),
    ("prop", 0x221D),
    ("infin", 0x221E),
    ("ang", 0x2220),
    ("and", 0x2227),
    ("or", 0x2228),
    ("cap", 0x2229),
    ("cup", 0x222A),
    ("int", 0x222B),
    ("there4", 0x2234),
    ("sim", 0x223C),
    ("cong", 0x2245),
    ("asymp", 0x2248),
    ("ne", 0x2260),
    ("equiv", 0x2261),
    ("le", 0x2264),
    ("ge", 0x2265),
    ("sub", 0x2282),
    ("sup", 0x2283),
    ("nsub", 0x2284),
    ("sube", 0x2286),
    ("supe", 0x2287),
    ("oplus", 0x2295),
    ("otimes", 0x2297),
    ("perp", 0x22A5),
    ("sdot", 0x22C5),
    ("lceil", 0x2308),
    ("rceil", 0x2309),
    ("lfloor", 0x230A),
    ("rfloor", 0x230B),
    ("lang", 0x27E8),
    ("rang", 0x27E9),
    ("loz", 0x25CA),
    ("spades", 0x2660),
    ("clubs", 0x2663),
    ("hearts", 0x2665),
    ("diams", 0x2666),
    ("check", 0x2713),
    ("checkmark", 0x2713),
    ("cross", 0x2717),
    ("star", 0x2606),
    ("starf", 0x2605),
    ("phone", 0x260E),
    ("female", 0x2640),
    ("male", 0x2642),
    ("larrb", 0x21E4),
    ("rarrb", 0x21E5),
    ("middot", 0xB7),
    ("centerdot", 0xB7),
    ("half", 0xBD),
    ("dash", 0x2010),
    ("hyphen", 0x2010),
    ("nbsp", 0xA0),
];

/// Names that browsers accept without the trailing semicolon.
const LEGACY_EXTRA: &[(&str, u32)] = &[
    ("amp", 0x26),
    ("AMP", 0x26),
    ("lt", 0x3C),
    ("LT", 0x3C),
    ("gt", 0x3E),
    ("GT", 0x3E),
    ("quot", 0x22),
    ("QUOT", 0x22),
    ("COPY", 0xA9),
    ("REG", 0xAE),
];

struct Table {
    map: HashMap<&'static str, (char, bool)>,
    max_len: usize,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut map = HashMap::new();
        for (i, name) in LATIN1.iter().enumerate() {
            let c = char::from_u32(0xA0 + i as u32).unwrap_or('\u{FFFD}');
            map.insert(*name, (c, true));
        }
        for (i, name) in GREEK_UPPER.iter().enumerate() {
            if !name.is_empty() {
                let c = char::from_u32(0x391 + i as u32).unwrap_or('\u{FFFD}');
                map.insert(*name, (c, false));
            }
        }
        for (i, name) in GREEK_LOWER.iter().enumerate() {
            let c = char::from_u32(0x3B1 + i as u32).unwrap_or('\u{FFFD}');
            map.insert(*name, (c, false));
        }
        for &(name, cp) in OTHER {
            map.entry(name)
                .or_insert((char::from_u32(cp).unwrap_or('\u{FFFD}'), false));
        }
        for &(name, cp) in LEGACY_EXTRA {
            map.insert(name, (char::from_u32(cp).unwrap_or('\u{FFFD}'), true));
        }
        let max_len = map.keys().map(|k| k.len()).max().unwrap_or(1);
        Table { map, max_len }
    })
}

/// Result of a named reference lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityMatch {
    pub ch: char,
    /// Number of input characters consumed after the `&`, including any `;`.
    pub consumed: usize,
    /// Whether the match ended with a semicolon.
    pub semicolon: bool,
}

/// Finds the longest named reference at the start of `input` (which begins
/// right after the `&`).
pub fn lookup(input: &[char]) -> Option<EntityMatch> {
    let t = table();
    let mut name = String::new();
    let mut best: Option<EntityMatch> = None;
    for (i, &c) in input.iter().enumerate().take(t.max_len) {
        if !c.is_ascii_alphanumeric() {
            break;
        }
        name.push(c);
        if let Some(&(ch, legacy)) = t.map.get(name.as_str()) {
            let semi = input.get(i + 1) == Some(&';');
            if semi {
                best = Some(EntityMatch {
                    ch,
                    consumed: i + 2,
                    semicolon: true,
                });
            } else if legacy {
                best = Some(EntityMatch {
                    ch,
                    consumed: i + 1,
                    semicolon: false,
                });
            }
        }
    }
    best
}

/// Windows-1252 replacements for numeric references in 0x80..=0x9F.
pub fn c1_replacement(cp: u32) -> Option<char> {
    const TABLE: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    if (0x80..=0x9F).contains(&cp) {
        char::from_u32(TABLE[(cp - 0x80) as usize])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn longest_match_wins() {
        let m = lookup(&chars("notin; x")).unwrap();
        assert_eq!(m.ch, '\u{2209}');
        assert_eq!(m.consumed, 6);
        let m = lookup(&chars("notit;")).unwrap();
        assert_eq!(m.ch, '\u{AC}');
        assert_eq!(m.consumed, 3);
    }

    #[test]
    fn non_legacy_needs_semicolon() {
        assert!(lookup(&chars("hellip")).is_none());
        assert_eq!(lookup(&chars("hellip;")).unwrap().ch, '\u{2026}');
        assert_eq!(lookup(&chars("amp")).unwrap().ch, '&');
    }
}
