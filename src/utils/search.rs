use ib_pinyin::{
    matcher::PinyinMatcher,
    pinyin::{PinyinData, PinyinNotation},
};
use std::sync::OnceLock;

fn shared_pinyin_data() -> &'static PinyinData {
    static DATA: OnceLock<PinyinData> = OnceLock::new();
    DATA.get_or_init(|| PinyinData::new(PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter))
}

/// 零分配 ASCII 大小写不敏感子串检查
#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// 提取英文单词首字母串：
/// 仅匹配以 ASCII 字母开头的连续字母数字词（[A-Za-z][A-Za-z0-9]*），
/// 跳过纯数字（如 "01" / "2002"），连写词（如 "BIGBANG"）只取 1 个首字母。
/// 运行时现算、不持久化、不缓存。
pub fn ascii_initials(title: &str) -> String {
    let mut out = String::new();
    let bytes = title.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            if bytes[start].is_ascii_alphabetic() {
                out.push((bytes[start] as char).to_ascii_lowercase());
            }
        } else {
            i += 1;
        }
    }
    out
}

/// 英文缩写 query 护栏：仅 >=2 位纯 ASCII 字母/数字才走英文缩写路径
fn is_ascii_abbrev_query(key: &str) -> bool {
    key.len() >= 2
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// 预编译歌曲搜索匹配器：单次查询只构造一次 `PinyinMatcher`，避免万首曲库逐曲重建开销
pub struct TitleMatcher<'a> {
    is_empty: bool,
    key_lower: String,
    is_abbrev: bool,
    pinyin: Option<PinyinMatcher<'a>>,
}

impl<'a> TitleMatcher<'a> {
    pub fn new(query: &'a str) -> Self {
        let raw = query.trim();
        if raw.is_empty() {
            return Self {
                is_empty: true,
                key_lower: String::new(),
                is_abbrev: false,
                pinyin: None,
            };
        }
        let key_lower = raw.to_lowercase();
        let is_abbrev = is_ascii_abbrev_query(&key_lower);
        let pinyin = Some(
            PinyinMatcher::builder(raw)
                .pinyin_notations(PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter)
                .pinyin_data(shared_pinyin_data())
                .pinyin_case_insensitive(true)
                .is_pattern_partial(true)
                .build(),
        );
        Self {
            is_empty: false,
            key_lower,
            is_abbrev,
            pinyin,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.is_empty
    }

    pub fn matches(&self, title: &str) -> bool {
        if self.is_empty {
            return true;
        }
        let plain_hit = if self.key_lower.is_ascii() {
            contains_ascii_case_insensitive(title, &self.key_lower)
        } else {
            title.to_lowercase().contains(&self.key_lower)
        };
        if plain_hit {
            return true;
        }
        if self.is_abbrev && ascii_initials(title).contains(&self.key_lower) {
            return true;
        }
        self.pinyin
            .as_ref()
            .is_some_and(|matcher| matcher.is_match(title))
    }
}

/// 全项目唯一歌曲搜索匹配判定（供列表过滤与改名后是否清空搜索共用）。
/// 三路匹配任一命中即可：
/// 1) 原串大小写不敏感子串（覆盖英/数/俄/日/韩/标点/汉字）
/// 2) 英文词首字母连续子串（保守版：不跳词、不拆连写词、跳过纯数字）
/// 3) 简繁汉字拼音匹配（全拼、部分全拼、首字母、多音字）
pub fn matches_title(title: &str, query: &str) -> bool {
    TitleMatcher::new(query).matches(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_initials_skips_pure_numbers_and_keeps_compound_words() {
        assert_eq!(ascii_initials("01. Imagine Dragons - Believer"), "idb");
        assert_eq!(ascii_initials("Guns N' Roses"), "gnr");
        assert_eq!(ascii_initials("BIGBANG - Fantastic Baby"), "bfb");
    }

    #[test]
    fn pinyin_supports_uppercase_and_partial_full_pinyin() {
        assert!(matches_title("夜曲", "YQ"));
        assert!(matches_title("夜曲", "Yequ"));
        assert!(matches_title("夜曲", "yeq"));
        assert!(matches_title("青山", "qingsh"));
        assert!(matches_title("青山", "QS"));
    }

    #[test]
    fn matches_title_three_way_rules() {
        // 1) 原串与多语言
        assert!(matches_title("Кино - Группа крови", "группа"));
        assert!(matches_title("周杰伦 - 夜曲", "夜曲"));
        // 2) 英文首字母连续子串
        assert!(matches_title("Imagine Dragons - Believer", "id"));
        assert!(matches_title("Guns N' Roses", "gnr"));
        assert!(!matches_title("Imagine Dragons - Believer", "ib"));
        assert!(!matches_title("BIGBANG", "bb"));
        // 3) 简繁汉字全拼与简拼
        assert!(matches_title("周杰伦 - 夜曲", "yq"));
        assert!(matches_title("周杰伦 - 夜曲", "yequ"));
        assert!(matches_title("河圖 - 寵兒", "ce"));
        assert!(matches_title("河圖 - 青山有劍", "qingshan"));
    }

    #[test]
    fn title_matcher_matches_consistently_with_matches_title() {
        let cases = [
            ("周杰伦 - 夜曲", "yq"),
            ("周杰伦 - 夜曲", "yequ"),
            ("Imagine Dragons - Believer", "id"),
            ("Imagine Dragons - Believer", "ib"),
            ("Кино - Группа крови", "группа"),
            ("BIGBANG - Fantastic Baby", ""),
            ("BIGBANG - Fantastic Baby", "bb"),
        ];
        for (title, query) in cases {
            let m = TitleMatcher::new(query);
            assert_eq!(m.matches(title), matches_title(title, query));
        }
    }
}
