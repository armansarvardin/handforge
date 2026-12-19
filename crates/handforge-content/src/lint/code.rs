//! The implementation-free rule (design D5).
//!
//! Rust is parsed with `syn`: every `fn`, impl method and trait default method
//! must have a body that is a single `todo!`/`unimplemented!` (optionally with
//! a string message), closures and `macro_rules!` are not allowed, and usage
//! snippets (statements outside any function) may only bind and call — no
//! control flow. TypeScript is parsed with `oxc_parser`: bodies must be a
//! single `throw new Error("todo…")`.

use std::path::Path;

use handforge_core::model::Status;
use oxc_ast::ast::{
    Argument, ArrowFunctionExpression, DoWhileStatement, Expression, ForInStatement,
    ForOfStatement, ForStatement, Function, FunctionBody, IfStatement, Statement, SwitchStatement,
    WhileStatement,
};
use oxc_ast_visit::Visit as OxcVisit;
use oxc_syntax::scope::ScopeFlags;
use syn::spanned::Spanned;
use syn::visit::Visit;

use super::Sink;
use crate::load::LoadedChallenge;
use crate::mdscan::Doc;

/// Code-block languages that are not parsed (data, protocols, shells, pseudocode).
pub const UNCHECKED_LANGS: &[&str] = &[
    "text",
    "txt",
    "plaintext",
    "pseudo",
    "pseudocode",
    "shell",
    "sh",
    "bash",
    "zsh",
    "console",
    "json",
    "jsonl",
    "toml",
    "yaml",
    "yml",
    "http",
    "resp",
    "diff",
    "csv",
    "ini",
    "xml",
    "html",
    "css",
    "mermaid",
    "dot",
    "sql",
    "markdown",
    "md",
    "log",
    "hex",
    "regex",
];

/// Languages checked with the Rust parser.
pub const RUST_LANGS: &[&str] = &["rust", "rs"];

/// Languages checked with the TypeScript parser.
pub const TS_LANGS: &[&str] = &["ts", "typescript", "tsx", "js", "javascript", "jsx", "mjs"];

/// A violation inside a snippet. `line` is 1-based within the snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub line: usize,
    pub what: String,
}

/// Checks a Rust snippet or file. `Err` means it cannot be parsed.
pub fn check_rust(src: &str) -> Result<Vec<Violation>, String> {
    match syn::parse_file(src) {
        Ok(file) => {
            let mut v = RustChecker::default();
            v.visit_file(&file);
            Ok(v.violations)
        }
        Err(file_err) => {
            // A usage snippet: statements that are not items. Wrap them in a function.
            let wrapped = format!("fn __handforge_snippet__() {{\n{src}\n}}");
            let file = syn::parse_file(&wrapped).map_err(|_| format_syn_error(&file_err))?;
            let mut v = RustChecker {
                line_offset: 1,
                ..Default::default()
            };
            if let Some(syn::Item::Fn(f)) = file.items.first() {
                for stmt in &f.block.stmts {
                    v.visit_usage_stmt(stmt);
                }
            }
            Ok(v.violations)
        }
    }
}

/// Checks a Rust source file that must parse as a whole (starter files).
pub fn check_rust_file(src: &str) -> Result<Vec<Violation>, String> {
    let file = syn::parse_file(src).map_err(|e| format_syn_error(&e))?;
    let mut v = RustChecker::default();
    v.visit_file(&file);
    Ok(v.violations)
}

fn format_syn_error(e: &syn::Error) -> String {
    let l = e.span().start().line;
    format!("line {l}: {e}")
}

#[derive(Default)]
struct RustChecker {
    violations: Vec<Violation>,
    /// Lines added before the snippet by wrapping.
    line_offset: usize,
}

impl RustChecker {
    fn report(&mut self, span: proc_macro2::Span, what: String) {
        let line = span.start().line.saturating_sub(self.line_offset).max(1);
        self.violations.push(Violation { line, what });
    }

    fn check_body(&mut self, name: &str, block: &syn::Block) {
        if !is_placeholder_block(block) {
            self.report(
                block.span(),
                format!("function `{name}` has an implemented body; bodies must be only `todo!()` or `unimplemented!()`"),
            );
        }
    }

    fn visit_usage_stmt(&mut self, stmt: &syn::Stmt) {
        match stmt {
            syn::Stmt::Item(item) => self.visit_item(item),
            syn::Stmt::Local(local) => {
                if let Some(init) = &local.init {
                    self.visit_usage_expr(&init.expr);
                    if let Some((_, diverge)) = &init.diverge {
                        self.report(
                            diverge.span(),
                            "`let … else` is control flow, not usage".into(),
                        );
                    }
                }
            }
            syn::Stmt::Expr(e, _) => self.visit_usage_expr(e),
            syn::Stmt::Macro(_) => {}
        }
    }

    fn visit_usage_expr(&mut self, e: &syn::Expr) {
        let mut u = UsageChecker { found: vec![] };
        u.visit_expr(e);
        for (span, what) in u.found {
            self.report(span, what);
        }
        // Nested closures and items are caught by the regular visitor.
        let mut inner = RustChecker {
            line_offset: self.line_offset,
            ..Default::default()
        };
        inner.visit_expr(e);
        self.violations.extend(inner.violations);
    }
}

impl<'ast> Visit<'ast> for RustChecker {
    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        self.check_body(&f.sig.ident.to_string(), &f.block);
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        self.check_body(&f.sig.ident.to_string(), &f.block);
    }

    fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
        if let Some(b) = &f.default {
            self.check_body(&f.sig.ident.to_string(), b);
        }
    }

    fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
        self.report(
            c.span(),
            "closures are not allowed in content; describe the logic in prose or pseudocode".into(),
        );
    }

    fn visit_item_macro(&mut self, m: &'ast syn::ItemMacro) {
        if m.mac.path.is_ident("macro_rules") {
            self.report(
                m.span(),
                "`macro_rules!` definitions are not allowed in content".into(),
            );
        }
    }
}

/// Finds control flow inside usage statements.
struct UsageChecker {
    found: Vec<(proc_macro2::Span, String)>,
}

impl<'ast> Visit<'ast> for UsageChecker {
    fn visit_expr(&mut self, e: &'ast syn::Expr) {
        let what = match e {
            syn::Expr::If(_) => Some("`if`"),
            syn::Expr::Match(_) => Some("`match`"),
            syn::Expr::ForLoop(_) => Some("`for` loop"),
            syn::Expr::While(_) => Some("`while` loop"),
            syn::Expr::Loop(_) => Some("`loop`"),
            syn::Expr::Block(_) => Some("a block"),
            syn::Expr::Unsafe(_) => Some("an `unsafe` block"),
            syn::Expr::Async(_) => Some("an `async` block"),
            syn::Expr::TryBlock(_) => Some("a `try` block"),
            _ => None,
        };
        match what {
            Some(w) => self.found.push((
                e.span(),
                format!("usage examples may only bind and call; {w} is implementation logic"),
            )),
            None => syn::visit::visit_expr(self, e),
        }
    }

    // Closures are reported by RustChecker; don't descend into them here.
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
}

fn is_placeholder_block(block: &syn::Block) -> bool {
    if block.stmts.len() != 1 {
        return false;
    }
    let mac = match &block.stmts[0] {
        syn::Stmt::Macro(m) => &m.mac,
        syn::Stmt::Expr(syn::Expr::Macro(m), _) => &m.mac,
        _ => return false,
    };
    let Some(last) = mac.path.segments.last() else {
        return false;
    };
    if last.ident != "todo" && last.ident != "unimplemented" {
        return false;
    }
    if mac.tokens.is_empty() {
        return true;
    }
    // Optionally a single string literal message.
    syn::parse2::<syn::LitStr>(mac.tokens.clone()).is_ok()
}

/// Checks a TypeScript (or JavaScript) snippet. `Err` means it cannot be parsed.
pub fn check_typescript(src: &str, tsx: bool) -> Result<Vec<Violation>, String> {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = if tsx {
        oxc_span::SourceType::tsx()
    } else {
        oxc_span::SourceType::ts()
    };
    let ret = oxc_parser::Parser::new(&allocator, src, source_type).parse();
    if ret.panicked || !ret.errors.is_empty() {
        let msg = ret
            .errors
            .first()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "parse error".to_string());
        return Err(msg);
    }
    let mut v = TsChecker {
        src,
        violations: vec![],
    };
    v.visit_program(&ret.program);
    Ok(v.violations)
}

struct TsChecker<'s> {
    src: &'s str,
    violations: Vec<Violation>,
}

impl TsChecker<'_> {
    fn line(&self, offset: u32) -> usize {
        self.src[..(offset as usize).min(self.src.len())]
            .matches('\n')
            .count()
            + 1
    }

    fn report(&mut self, offset: u32, what: String) {
        let line = self.line(offset);
        self.violations.push(Violation { line, what });
    }

    fn control_flow(&mut self, offset: u32, what: &str) {
        self.report(
            offset,
            format!("usage examples may only declare and call; {what} is implementation logic"),
        );
    }
}

fn is_ts_placeholder(body: &FunctionBody<'_>) -> bool {
    if body.statements.len() != 1 {
        return false;
    }
    let Statement::ThrowStatement(t) = &body.statements[0] else {
        return false;
    };
    let Expression::NewExpression(n) = &t.argument else {
        return false;
    };
    let Expression::Identifier(id) = &n.callee else {
        return false;
    };
    if id.name != "Error" {
        return false;
    }
    match n.arguments.first() {
        Some(Argument::StringLiteral(s)) => s.value.to_ascii_lowercase().starts_with("todo"),
        _ => false,
    }
}

impl<'a> OxcVisit<'a> for TsChecker<'_> {
    fn visit_function(&mut self, f: &Function<'a>, _flags: ScopeFlags) {
        if let Some(body) = &f.body
            && !is_ts_placeholder(body)
        {
            let name =
                f.id.as_ref()
                    .map_or("(anonymous)".to_string(), |i| i.name.to_string());
            self.report(
                f.span.start,
                format!("function `{name}` has an implemented body; bodies must be only `throw new Error(\"todo\")`"),
            );
        }
    }

    fn visit_arrow_function_expression(&mut self, f: &ArrowFunctionExpression<'a>) {
        if f.expression || !is_ts_placeholder(&f.body) {
            self.report(
                f.span.start,
                "arrow functions must have a body of only `throw new Error(\"todo\")`".into(),
            );
        }
    }

    fn visit_if_statement(&mut self, s: &IfStatement<'a>) {
        self.control_flow(s.span.start, "`if`");
    }
    fn visit_for_statement(&mut self, s: &ForStatement<'a>) {
        self.control_flow(s.span.start, "a `for` loop");
    }
    fn visit_for_in_statement(&mut self, s: &ForInStatement<'a>) {
        self.control_flow(s.span.start, "a `for…in` loop");
    }
    fn visit_for_of_statement(&mut self, s: &ForOfStatement<'a>) {
        self.control_flow(s.span.start, "a `for…of` loop");
    }
    fn visit_while_statement(&mut self, s: &WhileStatement<'a>) {
        self.control_flow(s.span.start, "a `while` loop");
    }
    fn visit_do_while_statement(&mut self, s: &DoWhileStatement<'a>) {
        self.control_flow(s.span.start, "a `do…while` loop");
    }
    fn visit_switch_statement(&mut self, s: &SwitchStatement<'a>) {
        self.control_flow(s.span.start, "`switch`");
    }
}

/// Applies the implementation-free rule to every code block of a document.
pub(super) fn check_markdown_blocks(path: &Path, doc: &Doc, st: Option<Status>, sink: &mut Sink) {
    for (lang, code, line, indented) in doc.code_blocks() {
        let Some(lang) = lang else {
            sink.push(
                "code/missing-language",
                st,
                path,
                Some(line),
                "code block has no language tag; use `rust`, `ts`, `text`, `pseudo`, `shell`, …",
            );
            continue;
        };
        if indented || UNCHECKED_LANGS.contains(&lang) {
            continue;
        }
        let result = if RUST_LANGS.contains(&lang) {
            check_rust(code)
        } else if TS_LANGS.contains(&lang) {
            check_typescript(code, lang == "tsx" || lang == "jsx")
        } else {
            sink.push(
                "code/unsupported-language",
                st,
                path,
                Some(line),
                format!("`{lang}` code blocks cannot be checked for solution code; use rust or ts, or mark the block as `text` or `pseudo`"),
            );
            continue;
        };
        report(path, line, result, st, sink);
    }
}

fn report(
    path: &Path,
    fence_line: usize,
    result: Result<Vec<Violation>, String>,
    st: Option<Status>,
    sink: &mut Sink,
) {
    match result {
        Err(e) => sink.push(
            "code/unparseable",
            st,
            path,
            Some(fence_line),
            format!("code block cannot be parsed ({e}); fix the snippet or mark it as `text` or `pseudo`"),
        ),
        Ok(vs) => {
            for v in vs {
                sink.push("code/implementation", st, path, Some(fence_line + v.line), v.what);
            }
        }
    }
}

/// Applies the implementation-free rule to every Rust/TypeScript starter file.
pub(super) fn lint_starters(ch: &LoadedChallenge, status: Status, sink: &mut Sink) {
    let st = Some(status);
    let root = ch.dir.join("starters");
    for file in walk(&root) {
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Ok(src) = std::fs::read_to_string(&file) else {
            continue;
        };
        let result = match ext {
            "rs" => check_rust_file(&src),
            "ts" | "mts" => check_typescript(&src, false),
            "tsx" => check_typescript(&src, true),
            _ => continue,
        };
        match result {
            Err(e) => sink.push(
                "code/unparseable",
                st,
                &file,
                None,
                format!("starter file cannot be parsed ({e})"),
            ),
            Ok(vs) => {
                for v in vs {
                    sink.push("code/implementation", st, &file, Some(v.line), v.what);
                }
            }
        }
    }
}

/// Every file under `dir`, recursively, sorted.
pub fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_implemented_function_rejected() {
        // Scenario: Rust block with an implemented function.
        let v = check_rust("fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n").unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].line, 1);
        assert!(v[0].what.contains("`add`"));
    }

    #[test]
    fn signature_only_block_accepted() {
        // Scenario: Signature-only block accepted.
        let src = r#"
pub struct Cache { capacity: usize }
pub trait Store {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn len(&self) -> usize { todo!() }
}
impl Cache {
    pub fn new(capacity: usize) -> Self { todo!("allocate the table") }
    fn evict(&mut self) { unimplemented!() }
}
pub fn main() { todo!() }
const MAGIC: [u8; 2] = [0x1f, 0x8b];
"#;
        assert_eq!(check_rust(src).unwrap(), vec![]);
    }

    #[test]
    fn impl_methods_and_defaults_checked() {
        let src =
            "impl X { fn a(&self) -> u8 { 1 } }\ntrait T { fn b(&self) { println!(\"x\"); } }\n";
        let v = check_rust(src).unwrap();
        assert_eq!(v.len(), 2);
        assert!(v[0].what.contains("`a`"));
        assert_eq!(v[1].line, 2);
    }

    #[test]
    fn closures_and_macro_rules_rejected() {
        let v = check_rust("const F: fn(u8) -> u8 = |x| x + 1;\nmacro_rules! m { () => {} }\n")
            .unwrap();
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn usage_snippet_allowed_but_control_flow_rejected() {
        let ok = "let mut cache = Cache::new(1024);\ncache.put(\"k\", b\"v\".to_vec());\nassert_eq!(cache.get(\"k\"), Some(b\"v\".to_vec()));\n";
        assert_eq!(check_rust(ok).unwrap(), vec![]);
        let bad = "let mut total = 0;\nfor x in items {\n    total += x;\n}\n";
        let v = check_rust(bad).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].line, 2);
        assert!(v[0].what.contains("for"));
        let closure = "let f = items.iter().map(|x| x * 2).sum::<u32>();\n";
        assert_eq!(check_rust(closure).unwrap().len(), 1);
    }

    #[test]
    fn unparseable_block_is_an_error() {
        // Scenario: Unparseable code block.
        assert!(check_rust("fn broken( {").is_err());
    }

    #[test]
    fn typescript_rules() {
        let ok = "export interface Point { x: number; y: number }\nexport function render(p: Point): void {\n  throw new Error(\"todo\");\n}\nclass A { m(): number { throw new Error(\"todo: later\"); } }\nconst f = (): void => { throw new Error(\"todo\"); };\nrender({ x: 1, y: 2 });\n";
        assert_eq!(check_typescript(ok, false).unwrap(), vec![]);
        let bad = "function sum(xs: number[]): number {\n  return xs.reduce((a, b) => a + b, 0);\n}\nconst g = (x: number) => x * 2;\nif (true) { render(); }\n";
        let v = check_typescript(bad, false).unwrap();
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].what.contains("`sum`"));
        assert_eq!(v[1].line, 4);
        assert_eq!(v[2].line, 5);
        assert!(check_typescript("function (", false).is_err());
    }

    #[test]
    fn pseudocode_and_text_are_not_parsed() {
        // Scenario: Pseudocode allowed.
        let md = "```pseudo\nfor each node in graph:\n    relax(node)\n```\n\n```text\nanything goes\n```\n";
        let doc = Doc::parse(md);
        let mut sink = Sink::default();
        check_markdown_blocks(Path::new("guide.md"), &doc, Some(Status::Ready), &mut sink);
        assert!(sink.findings.is_empty(), "{:?}", sink.findings);
    }

    #[test]
    fn markdown_block_lines_and_languages() {
        let md = "# T\n\n```rust\nfn ok() { todo!() }\nfn bad() -> u8 { 3 }\n```\n\n```python\nprint(1)\n```\n\n```\nuntagged\n```\n";
        let doc = Doc::parse(md);
        let mut sink = Sink::default();
        check_markdown_blocks(Path::new("guide.md"), &doc, Some(Status::Draft), &mut sink);
        let f: Vec<_> = sink
            .findings
            .iter()
            .map(|f| (f.rule, f.line, f.severity))
            .collect();
        assert_eq!(
            f,
            vec![
                (
                    "code/implementation",
                    Some(5),
                    super::super::Severity::Error
                ),
                (
                    "code/unsupported-language",
                    Some(8),
                    super::super::Severity::Error
                ),
                (
                    "code/missing-language",
                    Some(12),
                    super::super::Severity::Warning
                ),
            ]
        );
    }
}
