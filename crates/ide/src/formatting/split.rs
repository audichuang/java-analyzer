//! 拆开写在同一行上的声明和语句，按 IntelliJ IDEA 默认的 Java 风格（"Keep when reformatting"
//! 里的 simple blocks / methods / classes 都关闭）：
//! - 编译单元里的 `package`、每个 `import`、每个顶层声明各占一行；
//! - 类、构造器前面的注解，以及方法、字段上写在关键字修饰符之前的注解，各占一行；
//! - 非空的块、类体、`switch` 块：`{` 之后和 `}` 之前换行，其中的成员、语句、`case` 各占一行，
//!   旧式 `case X:` 之后的语句也各占一行。
//!
//! IDEA 同样保留在一行里的不动：只有注释的块、只有常量的枚举体和枚举常量的类体（里面没有被拆开的方法体时）、
//! 数组初始化器、`if (x) return;` 这类不带花括号的子语句、`case 1: {`、匿名类里唯一的初始化块
//! （`new A() {{`）、关键字修饰符之后的注解、形参和局部变量的注解。方法、字段上没有关键字修饰符时，
//! 注解可能是紧挨着类型的 type-use 注解（`@Nullable String`，IDEA 认得的留在类型前面），语法上
//! 分不出来，也不拆。空的块（IDEA 会拆成两行）、紧跟在注释后面的、前面同一行有注释的 `case` 的
//! 语句、有语法错误的行也不动。范围格式化只拆选区里的空白。
//! 只插入换行，缩进交给普通的格式化。

use std::collections::HashMap;

use ide_db::TextEdit;
use syntax::{
    ast::{self, support::first_token_in_subtree, AstNode},
    Parse, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize,
};

use super::{is_type_decl, prev_non_whitespace, terminates};

/// 要插入的换行：每个是把两个 token 之间的空白（可能为空）换成换行。有 `range` 时只拆完全落在
/// 选区里的空白。
///
/// 拆出来的行没有"原来的缩进"，换行后面先放一段比任何行都深的缩进（格式化时会重排掉）：
/// 后面已经折开的续行就按标准的续行缩进重排，不去保持一个相对它并不存在的偏移。
pub(super) fn joined_line_breaks(
    parse: &Parse<ast::CompilationUnit>,
    text: &str,
    range: Option<TextRange>,
) -> Vec<TextEdit> {
    use SyntaxKind::*;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // 旧式 `case` 里的裸块（另起一行，或跟在别的语句后面）按 `case` 标签所在的行缩进，
    // 拆开后对不上：整个 `case` 和它的标签所在的行都不拆
    let mut frozen: Vec<(TextRange, TextSize)> = Vec::new();
    // 第二项：只在这个范围里另有（无条件的）换行时才拆，例如枚举体里有方法体被拆开
    let mut before: Vec<(SyntaxToken, Option<TextRange>)> = Vec::new();
    let mut add = |tokens: &mut dyn Iterator<Item = SyntaxToken>, only_if: Option<TextRange>| {
        before.extend(tokens.map(|t| (t, only_if)));
    };
    for node in parse.syntax_node().descendants() {
        if node.kind() == COMPILATION_UNIT {
            add(
                &mut node
                    .children()
                    .skip(1)
                    .filter_map(|n| first_token_in_subtree(&n)),
                None,
            );
        } else if let Some(body) = ast::ClassBody::cast(node.clone()) {
            let members: Vec<SyntaxNode> = body.members().map(|m| m.syntax().clone()).collect();
            let constants: Vec<SyntaxNode> =
                body.enum_constants().map(|c| c.syntax().clone()).collect();
            let Some(first) = constants.first().or(members.first()) else {
                continue;
            };
            let parent = node.parent().map(|p| p.kind());
            let double_brace = parent == Some(NEW_EXPR)
                && constants.is_empty()
                && members.len() == 1
                && members[0].kind() == INITIALIZER_BLOCK;
            if double_brace {
                continue;
            }
            // 只有常量的枚举体、枚举常量的类体：里面有别的换行（方法体被拆开）时才拆
            let only_if =
                (members.is_empty() || parent == Some(ENUM_CONSTANT)).then(|| node.text_range());
            if parent == Some(ENUM_CONSTANT) {
                // IDEA 在枚举常量的类体里只在方法前后换行
                let method = |i: usize| members.get(i).is_some_and(|m| m.kind() == METHOD_DECL);
                add(
                    &mut (0..members.len())
                        .filter(|&i| method(i) || (i > 0 && method(i - 1)))
                        .filter_map(|i| first_token_in_subtree(&members[i])),
                    only_if,
                );
                if members.len().checked_sub(1).is_some_and(method) {
                    add(&mut closing_brace(&node).into_iter(), only_if);
                }
                continue;
            }
            add(&mut first_token_in_subtree(first).into_iter(), only_if);
            add(
                &mut members.iter().filter_map(first_token_in_subtree),
                only_if,
            );
            add(&mut closing_brace(&node).into_iter(), only_if);
        } else if let Some(block) = ast::Block::cast(node.clone()) {
            add(
                &mut block
                    .statements()
                    .filter_map(|stmt| first_token_in_subtree(stmt.syntax())),
                None,
            );
            add(&mut closing_brace(&node).into_iter(), None);
        } else if let Some(block) = ast::SwitchBlock::cast(node.clone()) {
            add(
                &mut block
                    .cases()
                    .filter_map(|case| first_token_in_subtree(case.syntax())),
                None,
            );
            add(&mut closing_brace(&node).into_iter(), None);
        } else if let Some(case) = ast::SwitchCase::cast(node.clone()) {
            if !case.is_arrow() && case.statements().any(|stmt| bare_block(stmt.syntax())) {
                if let Some(label) = first_token_in_subtree(case.syntax()) {
                    frozen.push((case.syntax().text_range(), label.text_range().start()));
                }
                continue;
            }
            // 缩进按行首的 `case` 认出 case 体：`case` 前面同一行还有注释时不拆
            let label = first_token_in_subtree(case.syntax());
            let commented = label.as_ref().is_some_and(|label| {
                prev_non_whitespace(label).is_some_and(|p| p.kind().is_comment())
                    && !label
                        .prev_token()
                        .is_some_and(|t| t.kind() == WHITESPACE && t.text().contains('\n'))
            });
            if case.is_arrow() || commented {
                continue;
            }
            // 旧式 `case X:` 之后的语句；紧跟在 `:` 后面的块留在 `case` 这一行。语句按行首的
            // `case` 缩进：标签不在行首时，只在标签自己也被拆到行首时才拆
            let label_gap = label.as_ref().and_then(|label| {
                let prev = prev_non_whitespace(label)?;
                let gap = TextRange::new(prev.text_range().end(), label.text_range().start());
                (!label
                    .prev_token()
                    .is_some_and(|t| t.kind() == WHITESPACE && t.text().contains('\n')))
                .then_some(gap)
            });
            add(
                &mut case
                    .statements()
                    .filter_map(|stmt| first_token_in_subtree(stmt.syntax()))
                    .filter(|t| {
                        t.kind() != L_CURLY
                            || prev_non_whitespace(t).is_none_or(|p| p.kind() != COLON)
                    }),
                label_gap,
            );
        } else if let Some(modifiers) = ast::ModifierList::cast(node.clone()) {
            let wraps = match node.parent().map(|p| p.kind()) {
                Some(kind) if is_type_decl(kind) => true,
                // 没有关键字修饰符时可能是紧挨着类型（构造器的名字）的 type-use 注解
                Some(METHOD_DECL | FIELD_DECL | CONSTRUCTOR_DECL) => {
                    modifiers.keywords().next().is_some()
                }
                _ => false,
            };
            if !wraps {
                continue;
            }
            for element in node.children_with_tokens() {
                if element.kind().is_trivia() {
                    continue;
                }
                if element.kind() != ANNOTATION {
                    break;
                }
                let last = element.as_node().and_then(|n| n.last_token());
                add(
                    &mut last
                        .as_ref()
                        .and_then(syntax::algo::next_non_trivia_token)
                        .into_iter(),
                    None,
                );
            }
        }
    }
    let errors = parse.errors();
    // 同一行上的拆点共用对这一行的判断：一行很长时不能每个拆点都把整行扫一遍
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut line_ok: HashMap<usize, bool> = HashMap::new();
    let accepted: Vec<(TextRange, Option<TextRange>)> = before
        .iter()
        .filter_map(|(token, only_if)| {
            let at = token.text_range().start();
            if frozen.iter().any(|(case, _)| case.contains(at)) {
                return None;
            }
            let prev = prev_non_whitespace(token)?;
            // 紧跟在注释后面的不拆
            if prev.kind().is_comment() {
                return None;
            }
            let gap = TextRange::new(prev.text_range().end(), token.text_range().start());
            if text[gap].contains('\n') || range.is_some_and(|r| !r.contains_range(gap)) {
                return None;
            }
            let index = line_starts.partition_point(|&s| s <= usize::from(gap.start())) - 1;
            let ok = *line_ok.entry(index).or_insert_with(|| {
                let end = line_starts
                    .get(index + 1)
                    .map_or(text.len(), |&next| next - 1);
                let line = TextRange::new((line_starts[index] as u32).into(), (end as u32).into());
                // 续行的缩进跟着原来那一行走，拆开后对不上：这一行延续到下一行时整行不拆
                !(errors.iter().any(|e| e.range.intersect(line).is_some())
                    || frozen.iter().any(|(_, label)| line.contains(*label))
                    || continues_on_next_line(token, line))
            });
            ok.then_some((gap, *only_if))
        })
        .collect();
    if accepted.is_empty() {
        return Vec::new();
    }
    // 每个制表符至少和一个空格一样宽：比最长的行首空白多一个制表符就比任何行都深
    let deepest = "\t".repeat(
        text.lines()
            .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
            .max()
            .unwrap_or(0)
            + 1,
    );
    // 拆点两两不重叠：按起点排好后，范围里有没有无条件的拆点看起点不早于范围的第一个就够了
    let mut unconditional: Vec<TextRange> = accepted
        .iter()
        .filter(|(_, only_if)| only_if.is_none())
        .map(|(gap, _)| *gap)
        .collect();
    unconditional.sort_by_key(|gap| gap.start());
    let mut edits: Vec<TextEdit> = accepted
        .iter()
        .filter(|(_, only_if)| {
            only_if.is_none_or(|scope| {
                let first = unconditional.partition_point(|gap| gap.start() < scope.start());
                unconditional
                    .get(first)
                    .is_some_and(|gap| scope.contains_range(*gap))
            })
        })
        .map(|(gap, _)| TextEdit::replace(*gap, format!("{newline}{deepest}")))
        .collect();
    edits.sort_by_key(|edit| edit.range.start());
    edits.dedup_by_key(|edit| edit.range.start());
    edits
}

/// 选区 `range` 在插入 `breaks` 之后的文本里的位置（`breaks` 都完全落在选区里或选区外）。
/// 起点上的空白（可能为空）换成的换行算在选区里，选区仍从原来那一行开始。
pub(super) fn range_after_breaks(range: TextRange, breaks: &[TextEdit]) -> TextRange {
    let map = |offset: TextSize, start: bool| {
        let delta: i64 = breaks
            .iter()
            .filter(|b| b.range.end() < offset || (!start && b.range.end() == offset))
            .map(|b| b.new_text.len() as i64 - i64::from(u32::from(b.range.len())))
            .sum();
        TextSize::from((i64::from(u32::from(offset)) + delta) as u32)
    };
    TextRange::new(map(range.start(), true), map(range.end(), false))
}

/// `line` 的最后一段是否延续到下一行：行尾没有结束语句 / 声明，行里有没闭合的 `(` / `[`
/// （形参、实参之间的逗号对 `terminates` 来说也算结束），或者行首、行尾在跨行的 token（块注释、
/// 文本块）里（同 `wrap::line_breaks`）。
fn continues_on_next_line(token: &SyntaxToken, line: TextRange) -> bool {
    let mut current = token.clone();
    while let Some(prev) = current.prev_token() {
        if prev.text_range().end() <= line.start() {
            break;
        }
        current = prev;
    }
    let spans = |t: &SyntaxToken| {
        t.kind() != SyntaxKind::WHITESPACE
            && (t.text_range().start() < line.start() || t.text_range().end() > line.end())
    };
    let mut depth = 0usize;
    let mut last = None;
    let mut next = Some(current);
    while let Some(t) = next.filter(|t| t.text_range().start() < line.end()) {
        if spans(&t) {
            return true;
        }
        match t.kind() {
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACK => depth += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACK => depth = depth.saturating_sub(1),
            _ => {}
        }
        if !t.kind().is_trivia() {
            last = Some(t.clone());
        }
        next = t.next_token();
    }
    depth > 0 || last.is_some_and(|t| !terminates(&t))
}

/// `case` 里的语句 `stmt` 是裸块，不是紧跟在同一行 `case X:` 后面的那种。
fn bare_block(stmt: &SyntaxNode) -> bool {
    let Some(open) = first_token_in_subtree(stmt).filter(|t| t.kind() == SyntaxKind::L_CURLY)
    else {
        return false;
    };
    let same_line = open
        .prev_token()
        .is_some_and(|t| !(t.kind() == SyntaxKind::WHITESPACE && t.text().contains('\n')));
    !(same_line && prev_non_whitespace(&open).is_some_and(|p| p.kind() == SyntaxKind::COLON))
}

/// 块的 `}`，块里有内容时（紧跟在 `{` 后面的不算）。
fn closing_brace(node: &SyntaxNode) -> Option<SyntaxToken> {
    let close = node
        .children_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|t| t.kind() == SyntaxKind::R_CURLY)
        .last()?;
    let prev = prev_non_whitespace(&close)?;
    (prev.kind() != SyntaxKind::L_CURLY).then_some(close)
}
