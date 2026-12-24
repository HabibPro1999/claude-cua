//! A later call can declare the same name again.
//!
//! Top-level `const`, `let` and `class` declarations become `var`. Declarations inside
//! blocks, loops and functions keep their scope.

use oxc_allocator::Allocator;
use oxc_ast::ast::{Statement, VariableDeclarationKind};
use oxc_parser::Parser;
use oxc_span::{GetSpan as _, SourceType};
use std::borrow::Cow;

/// The code with its top-level declarations repeatable. Code with a syntax error is returned
/// as it is, for the engine to report.
pub(crate) fn redeclarable(code: &str) -> Cow<'_, str> {
    let allocator = Allocator::default();
    // A module is what allows `await` at the top level.
    let parsed = Parser::new(&allocator, code, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return Cow::Borrowed(code);
    }
    let mut out = String::with_capacity(code.len() + 32);
    let mut copied = 0;
    for statement in &parsed.program.body {
        let span = statement.span();
        let (start, end) = (span.start as usize, span.end as usize);
        match statement {
            Statement::VariableDeclaration(declaration) => {
                let keyword = match declaration.kind {
                    VariableDeclarationKind::Const => "const",
                    VariableDeclarationKind::Let => "let",
                    _ => continue,
                };
                out.push_str(&code[copied..start]);
                out.push_str("var");
                copied = start + keyword.len();
            }
            Statement::ClassDeclaration(class) => {
                let Some(name) = &class.id else { continue };
                out.push_str(&code[copied..start]);
                out.push_str("var ");
                out.push_str(&name.name);
                out.push_str(" = ");
                out.push_str(&code[start..end]);
                out.push(';');
                copied = end;
            }
            _ => {}
        }
    }
    if copied == 0 {
        return Cow::Borrowed(code);
    }
    out.push_str(&code[copied..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::redeclarable;

    #[test]
    fn top_level_declarations_become_var() {
        assert_eq!(redeclarable("const a = 1; let b = 2;"), "var a = 1; var b = 2;");
        assert_eq!(redeclarable("const { a, b } = await load();"), "var { a, b } = await load();");
        assert_eq!(redeclarable("class A {}\n(1)"), "var A = class A {};\n(1)");
        assert_eq!(redeclarable("const é = '€'; let b"), "var é = '€'; var b");
    }

    #[test]
    fn everything_else_stays() {
        for code in [
            "for (const x of xs) { let y = x; }",
            "function f() { const z = 1; return z; }",
            r#"var s = "const x = 1";"#,
            // A syntax error is left for the engine to report.
            "const = oops",
        ] {
            assert_eq!(redeclarable(code), code);
        }
    }
}
