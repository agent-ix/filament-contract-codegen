//! The concrete-playback block Kani prints on the console.
//!
//! Kani's report carries no concrete playback. The falsifying playback is a Rust unit test Kani
//! prints on stdout, and [`select_counterexample`] extracts that one fenced block from the
//! console text. It reads a payload to hand on verbatim, never a verdict: whether a run
//! falsified is decided by the report alone, and the block is looked up only after the report
//! names a failed property check.
//!
//! This is the sole reader of Kani's printed playback wording. It provides typed entries and a
//! typed refusal to witness decoding; the report remains the sole verdict source (AD-004 L-6).

use ix_trace_rs::implements;
use syn::{punctuated::Punctuated, Expr, LitInt, Macro, Pat, PathArguments, Stmt, Token};

const PLAYBACK_HEADER: &str = "Concrete playback unit test";
const PLAYBACK_FENCE: &str = "```";
const PLAYBACK_ENTRY_POINT: &str = "kani::concrete_playback_run";
const PLAYBACK_COVER_MARKER: &str = "/// Check for `cover`";

/// Caller-supplied bounds for reading and decoding a retained Kani witness.
///
/// ```compile_fail
/// let _ = filament_contract_codegen::WitnessDecodeLimits::default();
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WitnessDecodeLimits {
    /// Maximum transcript bytes accepted before parsing.
    pub bytes: usize,
    /// Maximum concrete values read from the selected playback.
    pub values: usize,
}

/// One fenced concrete-playback block Kani printed, with the `module::harness` path it is headed
/// for ("Concrete playback unit test for `<harness>`:").
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaybackBlock<'a> {
    /// The path in the block's heading; empty when the heading names none.
    pub harness: &'a str,
    /// The unit test between the fences, trimmed, verbatim.
    pub test: &'a str,
    /// Whether the block witnesses a failed property: it runs the playback entry point and is not
    /// the playback of a satisfied cover, which witnesses reachability.
    pub counterexample: bool,
}

/// Every playback block in `text`, in print order. A fence with no closing fence ends the scan.
pub fn playback_blocks(text: &str) -> Vec<PlaybackBlock<'_>> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some((_, after_header)) = rest.split_once(PLAYBACK_HEADER) {
        let Some((heading, after_open)) = after_header.split_once(PLAYBACK_FENCE) else {
            break;
        };
        let Some((body, after_close)) = after_open.split_once(PLAYBACK_FENCE) else {
            break;
        };
        let test = body.trim();
        blocks.push(PlaybackBlock {
            harness: heading.split('`').nth(1).unwrap_or_default(),
            test,
            counterexample: test.contains(PLAYBACK_ENTRY_POINT)
                && !test
                    .lines()
                    .any(|line| line.starts_with(PLAYBACK_COVER_MARKER)),
        });
        rest = after_close;
    }
    blocks
}

/// A concrete property playback selected by the Kani output reader.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CounterexamplePlayback {
    test: String,
}

impl CounterexamplePlayback {
    /// The unit test printed by Kani for the falsifying check.
    pub fn test(&self) -> &str {
        &self.test
    }
}

/// Selects a falsifying playback from console output for one harness.
pub fn select_counterexample(text: &str, harness: Option<&str>) -> Option<CounterexamplePlayback> {
    let blocks = playback_blocks(text);
    counterexample_from_blocks(&blocks, harness)
}

/// Selects a member's playback from blocks already scanned for the batch.
pub fn counterexample_from_blocks(
    blocks: &[PlaybackBlock<'_>],
    harness: Option<&str>,
) -> Option<CounterexamplePlayback> {
    blocks
        .iter()
        .find(|block| block.counterexample && harness.is_none_or(|path| block.harness == path))
        .map(|block| CounterexamplePlayback {
            test: block.test.to_owned(),
        })
}

/// Select playback of the named assertion even if another check also failed.
pub(crate) fn named_assertion_counterexample(
    blocks: &[PlaybackBlock<'_>],
    harness: &str,
    assertion: &str,
) -> Option<CounterexamplePlayback> {
    let plain = format!(": \"\"{assertion}\"\"\n");
    let formatted = format!(": \"\"{{}}\",\n{assertion:?}\"\n");
    blocks
        .iter()
        .find(|block| {
            block.counterexample
                && block.harness == harness
                && check_clause(block.test, harness, "").is_ok_and(|(kind, text)| {
                    matches!(kind, CheckKind::Assertion)
                        && (text.starts_with(&plain) || text.starts_with(&formatted))
                })
        })
        .map(|block| CounterexamplePlayback {
            test: block.test.to_owned(),
        })
}

const HARNESS_MARKER: &str = "/// Test generated for harness `";
const CHECK_MARKER: &str = "/// Check for `";

/// Stable reasons the Kani playback reader rejects a transcript.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaybackRefusalCode {
    /// The caller's byte ceiling was exceeded.
    BytesLimit,
    /// The caller's value ceiling was exceeded.
    ValuesLimit,
    /// A concrete byte was not an unsigned byte.
    ByteInvalid,
    /// The check kind was not an assertion or cover.
    CheckKind,
    /// A check heading was absent.
    CheckMissing,
    /// The check text was absent or malformed.
    CheckTextMissing,
    /// A rendered-value comment was absent.
    CommentMissing,
    /// The concrete-values vector was malformed.
    ConcreteValuesMalformed,
    /// The concrete-values vector was absent.
    ConcreteValuesMissing,
    /// Only a cover was present.
    Cover,
    /// The harness heading was absent.
    HarnessMissing,
    /// More than one assertion block was present.
    MultipleAssertions,
}

impl PlaybackRefusalCode {
    /// Every stable playback-reader refusal code.
    pub const fn all() -> &'static [Self] {
        &[
            Self::BytesLimit,
            Self::ValuesLimit,
            Self::ByteInvalid,
            Self::CheckKind,
            Self::CheckMissing,
            Self::CheckTextMissing,
            Self::CommentMissing,
            Self::ConcreteValuesMalformed,
            Self::ConcreteValuesMissing,
            Self::Cover,
            Self::HarnessMissing,
            Self::MultipleAssertions,
        ]
    }

    /// Finds a reader refusal code by its stable spelling.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::all()
            .iter()
            .copied()
            .find(|candidate| candidate.as_str() == code)
    }

    /// The stable code retained in the witness decoder's public failure envelope.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BytesLimit => "cg_witness_decode_bytes_limit",
            Self::ValuesLimit => "cg_witness_decode_values_limit",
            Self::ByteInvalid => "kani_witness_byte_invalid",
            Self::CheckKind => "kani_witness_check_kind_refused",
            Self::CheckMissing => "kani_witness_check_missing",
            Self::CheckTextMissing => "kani_witness_check_text_missing",
            Self::CommentMissing => "kani_witness_comment_missing",
            Self::ConcreteValuesMalformed => "kani_witness_concrete_vals_malformed",
            Self::ConcreteValuesMissing => "kani_witness_concrete_vals_missing",
            Self::Cover => "kani_witness_cover_refused",
            Self::HarnessMissing => "kani_witness_harness_missing",
            Self::MultipleAssertions => "kani_witness_multiple_assertions_refused",
        }
    }
}

/// Why a transcript did not decode: the typed cause and the identities the reader named.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlaybackRefusal {
    /// Stable machine-readable cause code.
    pub code: PlaybackRefusalCode,
    /// The source or input identity that first caused the refusal.
    pub source_id: String,
    /// Refusal context. Decode-limit refusals use the module symbol with `;bytes=N` or
    /// `;values=N` appended.
    pub context: String,
}

impl PlaybackRefusal {
    pub fn new(code: PlaybackRefusalCode, source_id: &str, context: &str) -> Self {
        Self {
            code,
            source_id: source_id.to_owned(),
            context: context.to_owned(),
        }
    }
}

/// One selected assertion playback block, read.
#[derive(Clone, Debug)]
pub struct Playback<'a> {
    pub source_len: usize,
    pub harness: &'a str,
    pub check_text: &'a str,
    /// The selected check clause after its kind, including Kani's outer quotes.
    pub check_clause: &'a str,
    /// Rendered values and their untyped bytes, one per `kani::any()` call.
    pub entries: Vec<(RenderedValue, Vec<u8>)>,
}

impl Playback<'_> {
    /// Whether Kani printed the generated assertion with this literal message.
    /// Kani wraps the message in two quoted layers and leaves the decoded check text empty.
    pub fn matches_generated_assertion_message(&self, message: &str) -> bool {
        let clause = format!(": \"\"{message}\"\"\n");
        self.check_clause.starts_with(&clause)
    }

    /// Whether Kani printed the generated postcondition assertion for `message`.
    /// The output reader owns Kani's quoting and format-argument syntax.
    pub fn matches_generated_postcondition(&self, message: &str) -> bool {
        let clause = format!(": \"\"{{}}\",\n{message:?}\"");
        self.check_clause
            .strip_prefix(&clause)
            .is_some_and(|rest| rest.starts_with('\n'))
    }

    /// Check the actual playback call and its arguments against the decoded witness.
    pub(crate) fn invokes_decoded_harness(&self, block: &str) -> bool {
        let Some((_, harness_symbol)) = self.harness.rsplit_once("::") else {
            return false;
        };
        let Ok(test) = syn::parse_str::<syn::ItemFn>(block) else {
            return false;
        };
        // Kani inserts its test beside the proof function in the selected module. Its emitted
        // body has only the concrete values and the call, so no local declaration can rebind
        // the proof symbol or the playback entry point.
        let [Stmt::Local(local), Stmt::Expr(Expr::Call(call), Some(_))] =
            test.block.stmts.as_slice()
        else {
            return false;
        };
        let (Expr::Path(entry), Some(Expr::Path(values)), Some(Expr::Path(target))) =
            (call.func.as_ref(), call.args.first(), call.args.last())
        else {
            return false;
        };
        test.sig.inputs.is_empty()
            && test.sig.generics.params.is_empty()
            && test
                .attrs
                .iter()
                .filter(|attribute| attribute.path().is_ident("test"))
                .count()
                == 1
            && test.attrs.iter().all(|attribute| {
                attribute.path().is_ident("doc") || attribute.path().is_ident("test")
            })
            && local.attrs.is_empty()
            && call.attrs.is_empty()
            && call.args.len() == 2
            && entry.qself.is_none()
            && entry.path.leading_colon.is_none()
            && entry.path.segments.len() == 2
            && entry.path.segments[0].ident == "kani"
            && entry.path.segments[1].ident == "concrete_playback_run"
            && entry
                .path
                .segments
                .iter()
                .all(|segment| matches!(segment.arguments, PathArguments::None))
            && values.qself.is_none()
            && values.path.is_ident("concrete_vals")
            && target.qself.is_none()
            && target.path.is_ident(harness_symbol)
            && values_match(local, &self.entries)
    }
}

fn values_match(local: &syn::Local, entries: &[(RenderedValue, Vec<u8>)]) -> bool {
    let Pat::Type(binding) = &local.pat else {
        return false;
    };
    let Some(init) = &local.init else {
        return false;
    };
    let Expr::Macro(values) = init.expr.as_ref() else {
        return false;
    };
    if !matches!(binding.pat.as_ref(), Pat::Ident(binding) if binding.ident == "concrete_vals" && binding.subpat.is_none())
        || !values.mac.path.is_ident("vec")
        || init.diverge.is_some()
    {
        return false;
    }
    let Ok(vectors) = values
        .mac
        .parse_body_with(Punctuated::<Macro, Token![,]>::parse_terminated)
    else {
        return false;
    };
    vectors.len() == entries.len()
        && vectors.iter().zip(entries).all(|(vector, (_, bytes))| {
            vector.path.is_ident("vec")
                && vector
                    .parse_body_with(Punctuated::<LitInt, Token![,]>::parse_terminated)
                    .is_ok_and(|literals| {
                        literals.len() == bytes.len()
                            && literals.iter().zip(bytes).all(|(literal, byte)| {
                                literal.base10_parse::<u8>().ok() == Some(*byte)
                            })
                    })
        })
}

/// A value rendered in Kani's decoded-value comment. The numeric spellings `0` and `1`
/// can denote either a Boolean or an integer; both interpretations are retained until the
/// persisted binding supplies the primitive type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderedValue {
    pub boolean: Option<bool>,
    pub integer: Option<i64>,
}

fn rendered_value(comment: &str) -> RenderedValue {
    let boolean = match comment.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    };
    RenderedValue {
        boolean,
        integer: comment.parse().ok(),
    }
}

/// The check kind Kani names in a block's `Check for` clause.
enum CheckKind {
    /// The only kind that witnesses falsity.
    Assertion,
    /// A reached cover statement.
    Cover,
    /// Any other kind Kani reports.
    Other,
}

/// The `Check for` line of `block`, found by its anchor rather than by searching the whole block
/// (Kani appends caller-controlled contract text to the harness doc line, which may contain the
/// same words): the check kind and the rest of the BLOCK after the kind's closing backtick.
/// Kani prints a contract harness's check text across several lines, so the rest of the block,
/// not of the line, is where the check text's closing quote is looked for.
fn check_clause<'a>(
    block: &'a str,
    source_id: &str,
    context: &str,
) -> Result<(CheckKind, &'a str), PlaybackRefusal> {
    let missing = || PlaybackRefusal::new(PlaybackRefusalCode::CheckMissing, source_id, context);
    let mut offset = 0;
    let line_start = block
        .split_inclusive('\n')
        .find_map(|line| {
            let start = offset + (line.len() - line.trim_start().len());
            offset += line.len();
            line.trim_start().starts_with(CHECK_MARKER).then_some(start)
        })
        .ok_or_else(missing)?;
    let (kind, rest) = block[line_start + CHECK_MARKER.len()..]
        .split_once('`')
        .ok_or_else(missing)?;
    let kind = match kind {
        "assertion" => CheckKind::Assertion,
        "cover" => CheckKind::Cover,
        _ => CheckKind::Other,
    };
    Ok((kind, rest))
}

/// The single assertion playback block of a run. A run may retain several blocks (a reached
/// cover alongside a falsified contract is ordinary); none or more than one assertion block
/// refuses rather than guessing which falsification is meant.
pub fn select_assertion_block<'a>(
    transcript: &'a str,
    source_id: &str,
    context: &str,
) -> Result<&'a str, PlaybackRefusal> {
    let starts: Vec<usize> = transcript
        .match_indices(HARNESS_MARKER)
        .map(|(start, _)| start)
        .collect();
    if starts.is_empty() {
        return Err(PlaybackRefusal::new(
            PlaybackRefusalCode::HarnessMissing,
            source_id,
            context,
        ));
    }
    let ends = starts
        .iter()
        .skip(1)
        .copied()
        .chain(std::iter::once(transcript.len()));
    let mut assertion = None;
    let (mut saw_cover, mut saw_other) = (false, false);
    for (start, end) in starts.iter().copied().zip(ends) {
        let block = &transcript[start..end];
        match check_clause(block, source_id, context)?.0 {
            CheckKind::Assertion if assertion.is_some() => {
                return Err(PlaybackRefusal::new(
                    PlaybackRefusalCode::MultipleAssertions,
                    source_id,
                    context,
                ));
            }
            CheckKind::Assertion => assertion = Some(block),
            CheckKind::Cover => saw_cover = true,
            CheckKind::Other => saw_other = true,
        }
    }
    assertion.ok_or_else(|| {
        let code = if saw_cover {
            PlaybackRefusalCode::Cover
        } else if saw_other {
            PlaybackRefusalCode::CheckKind
        } else {
            PlaybackRefusalCode::CheckMissing
        };
        PlaybackRefusal::new(code, source_id, context)
    })
}

/// Reads the harness symbol, check text and concrete entries of one assertion block.
pub fn read_block<'a>(
    block: &'a str,
    source_id: &str,
    context: &str,
    max_values: usize,
) -> Result<Playback<'a>, PlaybackRefusal> {
    let harness = block
        .strip_prefix(HARNESS_MARKER)
        .ok_or_else(|| {
            PlaybackRefusal::new(PlaybackRefusalCode::HarnessMissing, source_id, context)
        })?
        .split_once('`')
        .map(|(harness, _)| harness)
        .ok_or_else(|| {
            PlaybackRefusal::new(PlaybackRefusalCode::HarnessMissing, source_id, context)
        })?;
    let (_, after_kind) = check_clause(block, source_id, context)?;
    let no_text =
        || PlaybackRefusal::new(PlaybackRefusalCode::CheckTextMissing, source_id, context);
    // Kani always prints `: "` directly after the check kind; anything else is not a check text.
    let after_quote = after_kind.strip_prefix(": \"").ok_or_else(no_text)?;
    let check_text = &after_quote[..unescaped_quote(after_quote).ok_or_else(no_text)?];
    let entries = concrete_entries(block, harness, source_id, context, max_values)?;
    Ok(Playback {
        source_len: block.len(),
        harness,
        check_text,
        check_clause: after_kind,
        entries,
    })
}

/// Parses the sole assertion playback in a Kani transcript into typed entries.
///
/// # Errors
///
/// Returns a named playback refusal when the transcript has no unique assertion, malformed
/// concrete values, a transcript larger than `max_bytes`, or more values than `max_values`.
pub fn parse_assertion_playback<'a>(
    transcript: &'a str,
    source_id: &str,
    context: &str,
    max_bytes: usize,
    max_values: usize,
) -> Result<Playback<'a>, PlaybackRefusal> {
    if transcript.len() > max_bytes {
        return Err(PlaybackRefusal::new(
            PlaybackRefusalCode::BytesLimit,
            source_id,
            &format!("{context};bytes={max_bytes}"),
        ));
    }
    let block = select_assertion_block(transcript, source_id, context)?;
    let mut parsed = read_block(block, source_id, context, max_values)?;
    parsed.source_len = transcript.len();
    Ok(parsed)
}

/// The index of the first `"` in `text` not preceded by an odd number of backslashes.
fn unescaped_quote(text: &str) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find_map(|(index, ch)| {
        let quote = ch == '"' && !escaped;
        escaped = ch == '\\' && !escaped;
        quote.then_some(index)
    })
}

/// The body of the `[` at the start of `text` and what follows its matching `]`.
fn bracketed(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (index, ch) in text.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some((text.get(1..index)?, &text[index + 1..]));
                }
            }
            _ if index == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The `let concrete_vals: Vec<Vec<u8>> = vec![ ... ];` section of `block` as `(decoded-value
/// comment, untyped bytes)` pairs in declaration order. Each entry is found by its `vec![`, not
/// by its comment, so a value with no comment refuses instead of being skipped. A harness with
/// no `kani::any()` legitimately has no entries.
#[implements("FR-016-AC-1")]
fn concrete_entries(
    block: &str,
    harness: &str,
    source_id: &str,
    context: &str,
    max_values: usize,
) -> Result<Vec<(RenderedValue, Vec<u8>)>, PlaybackRefusal> {
    const VEC: &str = "vec![";
    let failure = |code| PlaybackRefusal::new(code, source_id, context);
    let after_marker = block
        .split_once("let concrete_vals")
        .ok_or_else(|| failure(PlaybackRefusalCode::ConcreteValuesMissing))?
        .1;
    let outer = after_marker
        .find(VEC)
        .ok_or_else(|| failure(PlaybackRefusalCode::ConcreteValuesMissing))?;
    let (mut body, suffix) = bracketed(&after_marker[outer + VEC.len() - 1..])
        .ok_or_else(|| failure(PlaybackRefusalCode::ConcreteValuesMalformed))?;
    let suffix = suffix
        .strip_prefix(';')
        .ok_or_else(|| failure(PlaybackRefusalCode::ConcreteValuesMalformed))?;
    let suffix = suffix.trim();
    let function = harness.rsplit("::").next().unwrap_or(harness);
    let call = format!("kani::concrete_playback_run(concrete_vals, {function});\n}}");
    let fenced_call = format!("{call}\n```");
    if !suffix.is_empty() && suffix != call && suffix != fenced_call {
        return Err(failure(PlaybackRefusalCode::ConcreteValuesMalformed));
    }
    let mut entries = Vec::new();
    while let Some(entry) = body.find(VEC) {
        if entries.len() >= max_values {
            return Err(PlaybackRefusal::new(
                PlaybackRefusalCode::ValuesLimit,
                source_id,
                &format!("{context};values={max_values}"),
            ));
        }
        let comment = body[..entry]
            .rfind("//")
            .map(|at| {
                let scope = &body[at + 2..entry];
                scope[..scope.find('\n').unwrap_or(scope.len())].trim()
            })
            .ok_or_else(|| failure(PlaybackRefusalCode::CommentMissing))?;
        let (inner, rest) = bracketed(&body[entry + VEC.len() - 1..])
            .ok_or_else(|| failure(PlaybackRefusalCode::ConcreteValuesMalformed))?;
        let bytes = inner
            .split(',')
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .map(|token| {
                token
                    .parse::<u8>()
                    .map_err(|_| failure(PlaybackRefusalCode::ByteInvalid))
            })
            .collect::<Result<Vec<_>, _>>()?;
        entries.push((rendered_value(comment), bytes));
        body = rest;
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-016-AC-1", "TC-026")]
    #[test]
    fn assertion_reader_types_rendered_values_and_refusals() {
        let transcript = "/// Test generated for harness `m::h`\n/// Check for `assertion`: \"x\"\nlet concrete_vals: Vec<Vec<u8>> = vec![\n// true\nvec![1],\n// -1\nvec![255, 255, 255, 255, 255, 255, 255, 255],\n];";
        let playback = parse_assertion_playback(transcript, "h", "m", 4096, 2)
            .expect("one assertion with two values parses");
        assert_eq!(playback.harness, "m::h");
        assert_eq!(playback.entries[0].0.boolean, Some(true));
        assert_eq!(playback.entries[0].0.integer, None);
        assert_eq!(playback.entries[1].0.integer, Some(-1));
        assert_eq!(playback.entries[1].0.boolean, None);

        let malformed = transcript.replace(": \"x\"", ": x");
        assert_eq!(
            parse_assertion_playback(&malformed, "h", "m", 4096, 2)
                .expect_err("missing check quotes refuse")
                .code,
            PlaybackRefusalCode::CheckTextMissing
        );
    }

    #[trace("FR-016-AC-1", "TC-026")]
    #[test]
    fn assertion_reader_consumes_one_complete_bounded_transcript() {
        let transcript = "/// Test generated for harness `m::h`\n/// Check for `assertion`: \"x\"\nlet concrete_vals: Vec<Vec<u8>> = vec![\n// true\nvec![1],\n];";
        let bounded = format!("{transcript}  \n");
        let playback = parse_assertion_playback(&bounded, "h", "m", 4096, 1)
            .expect("one complete bounded transcript parses");
        assert_eq!(playback.source_len, bounded.len());
        assert_eq!(playback.entries.len(), 1);

        for suffix in [" trailing", " vec![vec![2]];"] {
            let ambiguous = format!("{transcript}{suffix}");
            assert_eq!(
                parse_assertion_playback(&ambiguous, "h", "m", 4096, 1)
                    .expect_err("non-whitespace data after the outer vector refuses")
                    .code,
                PlaybackRefusalCode::ConcreteValuesMalformed
            );
        }
    }

    #[trace("FR-016-AC-1", "TC-026")]
    #[test]
    fn assertion_reader_accepts_only_the_complete_kani_playback_wrapper() {
        let wrapper = concat!(
            "Concrete playback unit test for `two::check`:\n```\n",
            "/// Test generated for harness `two::check`\n",
            "///\n",
            "/// Check for `assertion`: \"\"first\"\"\n\n",
            "#[test]\n",
            "fn kani_concrete_playback_check_1550118722174123344() {\n",
            "    let concrete_vals: Vec<Vec<u8>> = vec![\n",
            "        // 8\n",
            "        vec![8],\n",
            "        // 1\n",
            "        vec![1],\n",
            "    ];\n",
            "    kani::concrete_playback_run(concrete_vals, check);\n",
            "}\n```\n",
        );
        let playback = parse_assertion_playback(wrapper, "check", "two", 4096, 2)
            .expect("Kani's complete playback wrapper parses");
        assert_eq!(playback.source_len, wrapper.len());
        assert_eq!(playback.entries.len(), 2);
        let retained = wrapper
            .split_once("```\n")
            .and_then(|(_, body)| body.strip_suffix("\n```\n"))
            .expect("Kani's retained falsified outcome contains the inner harness");
        let playback = parse_assertion_playback(retained, "check", "two", 4096, 2)
            .expect("the retained falsified outcome parses");
        assert_eq!(playback.source_len, retained.len());
        assert_eq!(playback.entries.len(), 2);

        let second_vector = wrapper.replace(
            "    kani::concrete_playback_run(concrete_vals, check);",
            "    let extra: Vec<Vec<u8>> = vec![vec![2]];\n    kani::concrete_playback_run(concrete_vals, check);",
        );
        assert_eq!(
            parse_assertion_playback(&second_vector, "check", "two", 4096, 2)
                .expect_err("a second vector in the harness refuses")
                .code,
            PlaybackRefusalCode::ConcreteValuesMalformed
        );

        for suffix in [
            "\n arbitrary trailing text",
            "\n vec![vec![2]];",
            "\n kani::concrete_playback_run(concrete_vals, other);",
            "\n kani::concrete_playback_run(concrete_vals, check);\n    kani::concrete_playback_run(concrete_vals, check);",
        ] {
            let ambiguous = wrapper.replace("\n}\n```", &format!("\n}}{suffix}\n```\n"));
            assert_eq!(
                parse_assertion_playback(&ambiguous, "check", "two", 4096, 2)
                    .expect_err("noncanonical or ambiguous wrapper data refuses")
                    .code,
                PlaybackRefusalCode::ConcreteValuesMalformed
            );
        }
    }

    #[trace("FR-024-AC-13", "TC-035")]
    #[test]
    fn generated_postcondition_check_is_interpreted_in_output_reader() {
        let message = "operation `deposit`: postcondition `post.balance >= pre.balance` failed";
        let transcript = format!(
            "/// Test generated for harness `m::h`\n/// Check for `assertion`: \"\"{{}}\",\n{message:?}\"\nlet concrete_vals: Vec<Vec<u8>> = vec![];"
        );
        let playback = parse_assertion_playback(&transcript, "h", "m", 4096, 0)
            .expect("generated assertion parses");
        assert!(playback.matches_generated_postcondition(message));
        assert!(!playback.matches_generated_postcondition("another postcondition"));
    }

    #[trace("FR-017-AC-5", "FR-017-AC-12", "TC-027")]
    #[test]
    fn tc_027_playback_scanning_returns_the_property_block_and_stops_at_an_unterminated_fence() {
        let cover = "Concrete playback unit test for `h`:\n```\n/// Check for `cover`: \"c\"\nfn t() { kani::concrete_playback_run(v, h); }\n```\n";
        let property = "Concrete playback unit test for `h`:\n```\n/// Check for `assertion`: \"a\"\nfn u() { kani::concrete_playback_run(v, h); }\n```\n";
        let no_entry = "Concrete playback unit test for `h`:\n```\nfn b() {}\n```\n";
        let unterminated =
            "Concrete playback unit test for `h`:\n```\nfn c() { kani::concrete_playback_run(v, h); }";
        assert_eq!(
            select_counterexample(&format!("{cover}{no_entry}{property}"), None)
                .as_ref()
                .map(CounterexamplePlayback::test),
            Some("/// Check for `assertion`: \"a\"\nfn u() { kani::concrete_playback_run(v, h); }")
        );
        assert_eq!(
            select_counterexample(&format!("{cover}{no_entry}"), None),
            None
        );
        assert_eq!(
            select_counterexample(&format!("{cover}{unterminated}"), None),
            None
        );
        assert_eq!(select_counterexample("", None), None);
    }

    /// A block is taken by the path in its own heading: another harness's earlier failing block is
    /// never the answer, a path with no failing block gets none, and every block is listed under
    /// the path it is headed for.
    #[trace("FR-017-AC-23", "TC-043")]
    #[test]
    fn tc_043_a_playback_is_taken_by_the_path_it_is_headed_for() {
        let block = |path: &str, kind: &str, body: &str| {
            format!(
                "Concrete playback unit test for `{path}`:\n```\n/// Check for `{kind}`: \"c\"\nfn {body}() {{ kani::concrete_playback_run(v, h); }}\n```\n"
            )
        };
        let text = format!(
            "{}{}{}{}",
            block("a::check", "assertion", "first"),
            block("b::check", "cover", "cover_b"),
            block("b::check", "assertion", "second"),
            block("c::check", "cover", "cover_c"),
        );
        let taken = |path| select_counterexample(&text, Some(path));
        assert!(taken("a::check").is_some_and(|test| test.test().contains("fn first")));
        assert!(taken("b::check").is_some_and(|test| test.test().contains("fn second")));
        assert_eq!(
            taken("c::check"),
            None,
            "a cover block is not a counterexample"
        );
        assert_eq!(taken("d::check"), None);
        // The unfiltered scan still answers with the first failing block of the text.
        assert!(
            select_counterexample(&text, None).is_some_and(|test| test.test().contains("fn first"))
        );
        let blocks = playback_blocks(&text);
        assert_eq!(
            blocks
                .iter()
                .map(|block| (block.harness, block.counterexample))
                .collect::<Vec<_>>(),
            [
                ("a::check", true),
                ("b::check", false),
                ("b::check", true),
                ("c::check", false)
            ]
        );
    }
}
