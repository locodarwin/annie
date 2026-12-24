//! Colors for code. A language is a row in a table: its words, its comments and its
//! strings. One reader goes through all of them a line at a time; it knows what a string or
//! a comment looks like and nothing about what the code means, so a fragment is as good as
//! a whole file.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Comment,
    Quoted,
    Number,
    Word,
    Type,
    Name,
    Key,
    /// What isn't quite the program: `#include`, `@decorator`, `#[derive]`.
    Meta,
    Added,
    Removed,
}

pub type Tones = Vec<(Range<usize>, Tone)>;

struct Quote {
    open: &'static str,
    close: &'static str,
    /// A backslash keeps the next letter from ending it.
    escapes: bool,
    /// It can go on over lines.
    long: bool,
}

const fn quote(open: &'static str, close: &'static str, escapes: bool, long: bool) -> Quote {
    Quote {
        open,
        close,
        escapes,
        long,
    }
}

const DOUBLE: Quote = quote("\"", "\"", true, false);
const SINGLE: Quote = quote("'", "'", true, false);
const DOUBLE_RAW: Quote = quote("\"", "\"", false, false);
const SINGLE_RAW: Quote = quote("'", "'", false, false);
const TICKS: Quote = quote("`", "`", true, true);
const PLAIN: &[Quote] = &[DOUBLE, SINGLE];
const LONG: &[Quote] = &[quote("\"", "\"", true, true), quote("'", "'", true, true)];
const SLASHES: &[&str] = &["//"];
const HASH: &[&str] = &["#"];
const STARS: &[(&str, &str)] = &[("/*", "*/")];

#[derive(Clone, Copy, PartialEq)]
enum How {
    /// As the table says.
    Table,
    Markup,
    Diff,
    Markdown,
}

struct Language {
    /// The names it goes by, the first of them its own.
    names: &'static str,
    how: How,
    words: &'static str,
    types: &'static str,
    comments: &'static [&'static str],
    blocks: &'static [(&'static str, &'static str)],
    quotes: &'static [Quote],
    /// What besides letters can be in a name, and what a name can start with.
    also: &'static str,
    /// Case doesn't matter.
    folds: bool,
    /// A line that starts with this is `Meta`, up to the first space after it.
    line_meta: &'static str,
    /// A name after this is `Meta`.
    meta: &'static str,
    /// A name after this is a variable, which is `Key`.
    variable: &'static str,
    /// A name before one of these is `Key`.
    keys: &'static str,
    /// Names that start with a capital are types.
    capitals: bool,
    rust: bool,
}

const TABLE: Language = Language {
    names: "",
    how: How::Table,
    words: "",
    types: "",
    comments: &[],
    blocks: &[],
    quotes: PLAIN,
    also: "_",
    folds: false,
    line_meta: "",
    meta: "",
    variable: "",
    keys: "",
    capitals: true,
    rust: false,
};

const LANGUAGES: &[Language] = &[
    Language {
        names: "rust rs",
        words: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true type unsafe use where while yield",
        types: "bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[quote("\"", "\"", true, true)],
        rust: true,
        ..TABLE
    },
    Language {
        names: "c h",
        words: "auto break case const continue default do else enum extern for goto if inline register restrict return sizeof static struct switch typedef union volatile while true false NULL nullptr",
        types: "bool char double float int long short signed unsigned void size_t ssize_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t FILE",
        comments: SLASHES,
        blocks: STARS,
        line_meta: "#",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "c++ cpp cc cxx hpp hh arduino ino",
        words: "alignas alignof and auto break case catch class co_await co_return co_yield concept const const_cast consteval constexpr constinit continue decltype default delete do dynamic_cast else enum explicit export extern false final for friend goto if inline mutable namespace new noexcept not nullptr operator or override private protected public register reinterpret_cast requires return sizeof static static_assert static_cast struct switch template this thread_local throw true try typedef typeid typename union using virtual volatile while NULL",
        types: "bool char char8_t char16_t char32_t double float int long short signed unsigned void wchar_t size_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t string vector map",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[quote("R\"(", ")\"", false, true), DOUBLE, SINGLE],
        line_meta: "#",
        ..TABLE
    },
    Language {
        names: "c# csharp cs",
        words: "abstract as async await base break case catch checked class const continue default delegate do else enum event explicit extern false finally fixed for foreach get goto if implicit in init interface internal is lock nameof namespace new null operator out override params private protected public readonly record ref required return sealed set sizeof stackalloc static struct switch this throw true try typeof unchecked unsafe using value var virtual volatile when where while with yield",
        types: "bool byte char decimal double dynamic float int long nint nuint object sbyte short string uint ulong ushort void",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[
            quote("\"\"\"", "\"\"\"", false, true),
            quote("@\"", "\"", false, true),
            DOUBLE,
            SINGLE,
        ],
        line_meta: "#",
        ..TABLE
    },
    Language {
        names: "python py python3 pyi",
        words: "and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try while with yield True False None self",
        types: "bool bytes complex dict float frozenset int list object set str tuple type",
        comments: HASH,
        quotes: &[
            quote("\"\"\"", "\"\"\"", true, true),
            quote("'''", "'''", true, true),
            DOUBLE,
            SINGLE,
        ],
        meta: "@",
        ..TABLE
    },
    Language {
        names: "shell sh bash zsh fish console shellsession",
        words: "alias break case continue do done elif else esac eval exec exit export fi for function if in local readonly return select set shift source then trap unset until while",
        types: "awk cat cd chmod chown cp curl cut echo find git grep head kill ln ls make mkdir mv printf ps read rm sed sort sudo tail tar tee test touch tr uniq wc xargs",
        comments: HASH,
        quotes: &[
            quote("\"", "\"", true, true),
            quote("'", "'", false, true),
            quote("`", "`", true, false),
        ],
        also: "_-",
        variable: "$",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "json json5 jsonc",
        words: "true false null",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[DOUBLE],
        keys: ":",
        ..TABLE
    },
    Language {
        names: "toml",
        words: "true false inf nan",
        comments: HASH,
        quotes: &[
            quote("\"\"\"", "\"\"\"", true, true),
            quote("'''", "'''", false, true),
            DOUBLE,
            SINGLE_RAW,
        ],
        also: "_-.",
        line_meta: "[",
        keys: "=",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "yaml yml",
        words: "true false null yes no on off",
        comments: HASH,
        quotes: &[quote("\"", "\"", true, true), quote("'", "'", false, true)],
        also: "_-./",
        meta: "&*!",
        keys: ":",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "autoit au3",
        words: "and byref case const continuecase continueloop default dim do else elseif endfunc endif endselect endswitch endwith enum exit exitloop false for func global if in local next not null or redim return select static step switch then to true until volatile wend while with",
        comments: &[";"],
        blocks: &[("#comments-start", "#comments-end"), ("#cs", "#ce")],
        quotes: &[DOUBLE_RAW, SINGLE_RAW],
        folds: true,
        line_meta: "#",
        meta: "@",
        variable: "$",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "javascript js jsx mjs cjs node",
        words: "as async await break case catch class const continue debugger default delete do else export extends false finally for from function get if import in instanceof let new null of return set static super switch this throw true try typeof undefined var void while with yield",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[DOUBLE, SINGLE, TICKS],
        also: "_$",
        meta: "@",
        ..TABLE
    },
    Language {
        names: "typescript ts tsx mts",
        words: "abstract as asserts async await break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in infer instanceof interface is keyof let namespace new null of override private protected public readonly return satisfies set static super switch this throw true try type typeof undefined var void while with yield",
        types: "any bigint boolean never number object string symbol unknown",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[DOUBLE, SINGLE, TICKS],
        also: "_$",
        meta: "@",
        ..TABLE
    },
    Language {
        names: "html xml svg xhtml vue svelte",
        how: How::Markup,
        ..TABLE
    },
    Language {
        names: "css scss sass less",
        words: "important inherit initial unset auto none",
        comments: SLASHES,
        blocks: STARS,
        also: "_-",
        meta: "@",
        variable: "$",
        keys: ":",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "go golang",
        words: "break case chan const continue default defer else fallthrough false for func go goto if import interface iota map nil package range return select struct switch true type var",
        types: "any bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[DOUBLE, SINGLE, quote("`", "`", false, true)],
        ..TABLE
    },
    Language {
        names: "java",
        words: "abstract assert break case catch class const continue default do else enum extends false final finally for goto if implements import instanceof interface native new null package permits private protected public record return sealed static strictfp super switch synchronized this throw throws transient true try var volatile while yield",
        types: "boolean byte char double float int long short void",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[quote("\"\"\"", "\"\"\"", true, true), DOUBLE, SINGLE],
        meta: "@",
        ..TABLE
    },
    Language {
        names: "kotlin kt kts",
        words: "as break by catch class companion constructor continue data do else enum false final finally for fun if import in init inline interface internal is lateinit null object open operator out override package private protected public return sealed super suspend this throw true try typealias val var vararg when where while",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[quote("\"\"\"", "\"\"\"", false, true), DOUBLE, SINGLE],
        meta: "@",
        ..TABLE
    },
    Language {
        names: "swift",
        words: "actor as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough false fileprivate final for func guard if import in init inout internal is lazy let mutating nil open operator override private protocol public repeat return self static struct subscript super switch throw throws true try typealias var weak where while",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[quote("\"\"\"", "\"\"\"", true, true), DOUBLE],
        meta: "@#",
        ..TABLE
    },
    Language {
        names: "dart",
        words: "abstract as assert async await break case catch class const continue default deferred do dynamic else enum export extends extension external factory false final finally for get if implements import in interface is late library mixin new null on operator part required rethrow return sealed set static super switch sync this throw true try typedef var void while with yield",
        types: "bool double int num",
        comments: SLASHES,
        blocks: STARS,
        meta: "@",
        ..TABLE
    },
    Language {
        names: "scala",
        words: "abstract case catch class def do else enum extends false final finally for given if implicit import lazy match new null object override package private protected return sealed super then this throw trait true try type using val var while with yield",
        comments: SLASHES,
        blocks: STARS,
        quotes: &[quote("\"\"\"", "\"\"\"", false, true), DOUBLE, SINGLE],
        meta: "@",
        ..TABLE
    },
    Language {
        names: "sql mysql postgres postgresql sqlite plsql tsql",
        words: "add all alter and any as asc begin between by cascade case check column commit constraint create cross database default delete desc distinct drop else end except exists false foreign from full function grant group having if in index inner insert intersect into is join key left like limit not null offset on or order outer over partition primary procedure references returning revoke right rollback select set table then transaction trigger true truncate union unique update using values view when where with",
        types: "bigint binary bit blob boolean char date datetime decimal double float int integer interval json jsonb money numeric real serial smallint text time timestamp uuid varchar",
        comments: &["--"],
        blocks: STARS,
        quotes: &[
            quote("'", "'", false, true),
            DOUBLE_RAW,
            quote("`", "`", false, false),
        ],
        folds: true,
        meta: "@",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "lua",
        words: "and break do else elseif end false for function goto if in local nil not or repeat return self then true until while",
        comments: &["--"],
        blocks: &[("--[[", "]]")],
        quotes: &[DOUBLE, SINGLE, quote("[[", "]]", false, true)],
        ..TABLE
    },
    Language {
        names: "php",
        words: "abstract and array as break callable case catch class clone const continue declare default do echo else elseif empty enum extends false final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new null or print private protected public readonly require require_once return static switch this throw trait true try unset use var while xor yield",
        types: "bool float int iterable mixed never object string void",
        comments: &["//", "#"],
        blocks: STARS,
        quotes: LONG,
        meta: "@",
        variable: "$",
        ..TABLE
    },
    Language {
        names: "ruby rb",
        words: "alias and begin break case class def defined? do else elsif end ensure extend false for if in include module next nil not or private protected public raise redo require require_relative rescue retry return self super then true undef unless until when while yield attr_accessor attr_reader attr_writer",
        comments: HASH,
        blocks: &[("=begin", "=end")],
        quotes: LONG,
        also: "_?!",
        variable: "@:$",
        ..TABLE
    },
    Language {
        names: "perl pl pm",
        words: "and cmp defined die do each else elsif eq foreach for ge gt if keys last le local lt my ne next no not or our package print push redo ref require return say shift sub undef unless until use values while xor",
        comments: HASH,
        quotes: LONG,
        variable: "$@%",
        ..TABLE
    },
    Language {
        names: "r",
        words: "break else FALSE for function if in Inf NA NaN next NULL repeat return TRUE while library require",
        comments: HASH,
        quotes: LONG,
        also: "_.",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "zig",
        words: "align allowzero and anytype asm async await break callconv catch comptime const continue defer else enum errdefer error export extern false fn for if inline noalias noinline nosuspend null opaque or orelse packed pub resume return struct suspend switch test threadlocal true try undefined union unreachable usingnamespace var volatile while",
        types: "anyerror bool f16 f32 f64 f128 i8 i16 i32 i64 i128 isize noreturn type u8 u16 u32 u64 u128 usize void comptime_int comptime_float",
        comments: SLASHES,
        meta: "@",
        ..TABLE
    },
    Language {
        names: "powershell ps1 pwsh",
        words: "begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for foreach from function hidden if in param process return static switch throw trap try until using while true false null",
        comments: HASH,
        blocks: &[("<#", "#>")],
        quotes: &[
            quote("@\"", "\"@", false, true),
            quote("@'", "'@", false, true),
            quote("\"", "\"", false, true),
            quote("'", "'", false, true),
        ],
        also: "_-",
        folds: true,
        variable: "$",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "batch bat cmd",
        words: "call cd copy defined del do echo else endlocal errorlevel exist exit for goto if in md mkdir move not off on pause popd pushd rd ren rmdir set setlocal shift start title type",
        comments: &["::", "rem ", "REM "],
        quotes: &[DOUBLE_RAW],
        folds: true,
        variable: "%!",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "dockerfile docker containerfile",
        words: "ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL MAINTAINER ONBUILD RUN SHELL STOPSIGNAL USER VOLUME WORKDIR",
        comments: HASH,
        also: "_-",
        variable: "$",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "makefile make mk just justfile",
        words: "define else endef endif export ifdef ifeq ifndef ifneq include override unexport vpath",
        comments: HASH,
        also: "_-.",
        variable: "$",
        keys: ":=",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "ini conf cfg properties env desktop systemd editorconfig",
        words: "true false yes no on off",
        comments: &["#", ";"],
        quotes: &[DOUBLE],
        also: "_-.",
        line_meta: "[",
        keys: "=",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "nix",
        words: "assert else false if import in inherit let null or rec then true with",
        comments: HASH,
        blocks: STARS,
        quotes: &[
            quote("''", "''", false, true),
            quote("\"", "\"", true, true),
        ],
        also: "_-'",
        keys: "=",
        capitals: false,
        ..TABLE
    },
    Language {
        names: "diff patch",
        how: How::Diff,
        ..TABLE
    },
    Language {
        names: "markdown md",
        how: How::Markdown,
        ..TABLE
    },
];

/// What a line leaves open for the next.
enum Open {
    Nothing,
    Block(&'static str),
    Quote(usize),
    /// Rust's `r#"`, with what ends it.
    Raw(String),
    Tag,
}

struct Reader {
    language: &'static Language,
    words: HashSet<&'static str>,
    types: HashSet<&'static str>,
    open: Open,
}

fn language(name: &str) -> Option<&'static Language> {
    static NAMES: OnceLock<Vec<(&str, &Language)>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let names = |l: &'static Language| l.names.split(' ').map(move |n| (n, l));
        LANGUAGES.iter().flat_map(names).collect()
    });
    let found = names.iter().find(|(n, _)| *n == name);
    found.map(|(_, language)| *language)
}

pub fn is_known(name: &str) -> bool {
    language(&name.to_lowercase()).is_some()
}

/// The colors of each line, or nothing for a language that isn't in the table.
pub fn tones<'a>(name: &str, lines: impl Iterator<Item = &'a str>) -> Vec<Tones> {
    let name = name
        .trim_start_matches(['{', '.'])
        .trim_end_matches('}')
        .to_lowercase();
    let Some(language) = language(&name) else {
        return Vec::new();
    };
    let mut reader = Reader {
        language,
        words: language.words.split(' ').collect(),
        types: language.types.split(' ').collect(),
        open: Open::Nothing,
    };
    lines
        .map(|line| match language.how {
            How::Table => reader.line(line),
            How::Markup => reader.markup(line),
            How::Diff => diff(line),
            How::Markdown => markdown(line),
        })
        .collect()
}

/// Where a quote that began before `from` ends, or None if this line doesn't end it.
fn end_of(line: &str, mut from: usize, quote: &Quote) -> Option<usize> {
    let bytes = line.as_bytes();
    while from < bytes.len() {
        if quote.escapes && bytes[from] == b'\\' {
            from += 2;
            continue;
        }
        if line.as_bytes()[from..].starts_with(quote.close.as_bytes()) {
            return Some(from + quote.close.len());
        }
        from += 1;
    }
    None
}

impl Reader {
    fn line(&mut self, line: &str) -> Tones {
        let language = self.language;
        let bytes = line.as_bytes();
        let mut out = Tones::new();
        let mut at = match &self.open {
            Open::Nothing | Open::Tag => 0,
            Open::Block(close) => match line.find(close) {
                Some(i) => {
                    out.push((0..i + close.len(), Tone::Comment));
                    i + close.len()
                }
                None => return vec![(0..line.len(), Tone::Comment)],
            },
            Open::Quote(quote) => match end_of(line, 0, &language.quotes[*quote]) {
                Some(end) => {
                    out.push((0..end, Tone::Quoted));
                    end
                }
                None => return vec![(0..line.len(), Tone::Quoted)],
            },
            Open::Raw(close) => match line.find(close.as_str()) {
                Some(i) => {
                    out.push((0..i + close.len(), Tone::Quoted));
                    i + close.len()
                }
                None => return vec![(0..line.len(), Tone::Quoted)],
            },
        };
        self.open = Open::Nothing;
        let head = line.len() - line.trim_start().len();

        'line: while at < bytes.len() {
            let b = bytes[at];
            if b == b' ' || b == b'\t' {
                at += 1;
                continue;
            }
            let rest = &line[at..];
            if let Some((open, close)) = language
                .blocks
                .iter()
                .find(|(open, _)| rest.starts_with(open))
            {
                match line[at + open.len()..].find(close) {
                    Some(i) => {
                        let end = at + open.len() + i + close.len();
                        out.push((at..end, Tone::Comment));
                        at = end;
                        continue;
                    }
                    None => {
                        out.push((at..line.len(), Tone::Comment));
                        self.open = Open::Block(close);
                        return out;
                    }
                }
            }
            // `#` in the middle of a word, as in `$#` or a color, starts no comment.
            let apart = at == 0 || matches!(bytes[at - 1], b' ' | b'\t' | b';' | b'(' | b')');
            if language.comments.iter().any(|c| {
                rest.starts_with(c)
                    && (apart
                        || c.len() > 1 && !c.starts_with('/')
                        || rest.starts_with("//") && bytes[at - 1] != b':')
            }) {
                out.push((at..line.len(), Tone::Comment));
                return out;
            }
            if at == head && !language.line_meta.is_empty() && rest.starts_with(language.line_meta)
            {
                let space = rest[1..].len() - rest[1..].trim_start().len();
                let end = match language.line_meta {
                    "[" => rest.rfind(']').map_or(rest.len(), |i| i + 1),
                    _ => rest[1 + space..]
                        .find(' ')
                        .map_or(rest.len(), |i| 1 + space + i),
                };
                out.push((at..at + end, Tone::Meta));
                at += end;
                let header = line[at..].trim_start();
                if header.starts_with('<') && line[head..].contains("include") {
                    out.push((at..line.len(), Tone::Quoted));
                    return out;
                }
                continue;
            }
            if language.rust {
                if let Some(end) = self.rust(line, at, &mut out) {
                    at = end;
                    continue;
                }
                if !matches!(self.open, Open::Nothing) {
                    return out;
                }
            }
            for (i, quote) in language.quotes.iter().enumerate() {
                if !rest.starts_with(quote.open) {
                    continue;
                }
                let end = end_of(line, at + quote.open.len(), quote);
                let to = end.unwrap_or(line.len());
                let key = !language.keys.is_empty()
                    && line[to..]
                        .trim_start()
                        .starts_with(|c| language.keys.contains(c));
                out.push((at..to, if key { Tone::Key } else { Tone::Quoted }));
                if end.is_none() && quote.long {
                    self.open = Open::Quote(i);
                }
                at = to;
                continue 'line;
            }
            let c = rest.chars().next().unwrap_or(' ');
            if c.is_ascii_digit() {
                let mut end = at + 1;
                while end < bytes.len() {
                    let sign = matches!(bytes[end], b'+' | b'-')
                        && matches!(bytes[end - 1], b'e' | b'E')
                        && !rest.starts_with("0x");
                    let dot =
                        bytes[end] == b'.' && bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
                    if !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || sign || dot) {
                        break;
                    }
                    end += 1;
                }
                out.push((at..end, Tone::Number));
                at = end;
                continue;
            }
            let named = |c: char| c.is_alphanumeric() || language.also.contains(c);
            let name = |s: &str| s.find(|c| !named(c)).unwrap_or(s.len());
            for (signs, tone) in [(language.variable, Tone::Key), (language.meta, Tone::Meta)] {
                if !signs.contains(c) {
                    continue;
                }
                let after = &rest[1..];
                let braces = after.starts_with('{') as usize;
                let len = name(&after[braces..]);
                if len > 0 {
                    let end = at + 1 + braces + len;
                    let end = end + (braces > 0 && line[end..].starts_with('}')) as usize;
                    out.push((at..end, tone));
                    at = end;
                    continue 'line;
                }
            }
            if !(c.is_alphabetic() || c == '_' || c == '$' && language.also.contains(c)) {
                at += c.len_utf8();
                continue;
            }
            let end = at + name(rest);
            let word = &line[at..end];
            let folded = word.to_lowercase();
            let word = if language.folds {
                folded.as_str()
            } else {
                word
            };
            let after = line[end..].trim_start();
            let keyed =
                !language.keys.is_empty() && after.starts_with(|c| language.keys.contains(c));
            let first = c.is_uppercase();
            let tone = if keyed {
                Some(Tone::Key)
            } else if self.words.contains(word) {
                Some(Tone::Word)
            } else if self.types.contains(word) {
                Some(Tone::Type)
            } else if line[end..].starts_with('(')
                || language.rust && line[end..].starts_with("!") && !after.starts_with("!=")
            {
                Some(Tone::Name)
            } else if first && language.capitals {
                Some(Tone::Type)
            } else {
                None
            };
            if let Some(tone) = tone {
                out.push((at..end, tone));
            }
            at = end;
        }
        out
    }

    /// Rust's raw strings, letters, lifetimes and attributes.
    fn rust(&mut self, line: &str, at: usize, out: &mut Tones) -> Option<usize> {
        let rest = &line[at..];
        let raw = rest.strip_prefix("br").or(rest.strip_prefix('r'));
        if let Some(raw) = raw {
            let signs = raw.len() - raw.trim_start_matches('#').len();
            if raw[signs..].starts_with('"') {
                let from = at + rest.len() - raw.len() + signs + 1;
                let close = format!("\"{}", "#".repeat(signs));
                let end = line[from..].find(&close).map(|i| from + i + close.len());
                out.push((at..end.unwrap_or(line.len()), Tone::Quoted));
                if end.is_none() {
                    self.open = Open::Raw(close);
                }
                return end;
            }
        }
        if let Some(after) = rest.strip_prefix('\'') {
            let letter = after.chars().next()?;
            let end = match letter {
                '\\' => after[1..]
                    .char_indices()
                    .skip(1)
                    .find(|(_, c)| *c == '\'')
                    .map(|(i, _)| at + i + 3),
                c => after[c.len_utf8()..]
                    .starts_with('\'')
                    .then_some(at + c.len_utf8() + 2),
            };
            if let Some(end) = end {
                out.push((at..end, Tone::Quoted));
                return Some(end);
            }
            let len = after
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            out.push((at..at + 1 + len, Tone::Meta));
            return Some(at + 1 + len);
        }
        if rest.starts_with("#[") || rest.starts_with("#![") {
            let end = rest.find(']').map_or(line.len(), |i| at + i + 1);
            out.push((at..end, Tone::Meta));
            return Some(end);
        }
        None
    }

    fn markup(&mut self, line: &str) -> Tones {
        let mut out = Tones::new();
        let mut at = 0;
        while at < line.len() {
            match self.open {
                Open::Block(close) => {
                    let end = line[at..].find(close).map(|i| at + i + close.len());
                    out.push((at..end.unwrap_or(line.len()), Tone::Comment));
                    let Some(end) = end else { return out };
                    at = end;
                    self.open = Open::Nothing;
                }
                Open::Tag => {
                    let rest = &line[at..];
                    let c = rest.chars().next().unwrap_or(' ');
                    match c {
                        '>' => {
                            out.push((at..at + 1, Tone::Word));
                            self.open = Open::Nothing;
                            at += 1;
                        }
                        '"' | '\'' => {
                            let end = rest[1..].find(c).map_or(line.len(), |i| at + i + 2);
                            out.push((at..end, Tone::Quoted));
                            at = end;
                        }
                        c if c.is_alphabetic() || matches!(c, '@' | ':' | '_') => {
                            let ends = |c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/');
                            let end = at + rest.find(ends).unwrap_or(rest.len());
                            out.push((at..end, Tone::Key));
                            at = end;
                        }
                        c => at += c.len_utf8(),
                    }
                }
                _ => {
                    let Some(i) = line[at..].find(['<', '&']).map(|i| at + i) else {
                        return out;
                    };
                    let rest = &line[i..];
                    if rest.starts_with("<!--") {
                        self.open = Open::Block("-->");
                        at = i;
                    } else if let Some(tag) = rest.strip_prefix('<') {
                        let name = tag.trim_start_matches(['/', '!', '?']);
                        let start = rest.len() - name.len();
                        let ends = |c: char| c.is_whitespace() || matches!(c, '>' | '/');
                        let end = i + start + name.find(ends).unwrap_or(name.len());
                        out.push((i..end, Tone::Word));
                        self.open = Open::Tag;
                        at = end;
                    } else {
                        let end = rest
                            .find(';')
                            .filter(|e| *e < 12)
                            .map_or(i + 1, |e| i + e + 1);
                        out.push((i..end, Tone::Number));
                        at = end;
                    }
                }
            }
        }
        out
    }
}

fn diff(line: &str) -> Tones {
    let tone = match line {
        l if l.starts_with("+++") || l.starts_with("---") => Tone::Comment,
        l if l.starts_with("@@") => Tone::Meta,
        l if l.starts_with('+') => Tone::Added,
        l if l.starts_with('-') => Tone::Removed,
        l if l.starts_with("diff") || l.starts_with("index") => Tone::Comment,
        _ => return Tones::new(),
    };
    vec![(0..line.len(), tone)]
}

fn markdown(line: &str) -> Tones {
    let marks = crate::md::marks(line);
    let text = &line[marks.text..];
    let mut out = Tones::new();
    if marks.text > 0 {
        out.push((0..marks.text, Tone::Name));
    }
    if text.starts_with('#') || text.starts_with("```") || text.starts_with("---") {
        out.push((marks.text..line.len(), Tone::Word));
        return out;
    }
    let mut from = marks.text;
    while let Some(i) = line[from..].find('`').map(|i| from + i) {
        let Some(end) = line[i + 1..].find('`').map(|e| i + e + 2) else {
            break;
        };
        out.push((i..end, Tone::Quoted));
        from = end;
    }
    out
}
