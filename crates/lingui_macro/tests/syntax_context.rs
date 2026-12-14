use std::collections::HashSet;

use swc_core::common::comments::SingleThreadedComments;
use swc_core::common::sync::Lrc;
use swc_core::common::{FileName, Globals, Mark, SourceMap, SyntaxContext, GLOBALS};
use swc_core::ecma::ast::Ident;
use swc_core::ecma::parser::{Parser, StringInput, Syntax, TsSyntax};
use swc_core::ecma::transforms::base::resolver;
use swc_core::ecma::visit::{fold_pass, Visit, VisitWith};

struct CollectContexts {
    name: &'static str,
    contexts: HashSet<SyntaxContext>,
}

impl Visit for CollectContexts {
    fn visit_ident(&mut self, ident: &Ident) {
        if &*ident.sym == self.name {
            self.contexts.insert(ident.ctxt);
        }
    }
}

// Turbopack runs SWC plugins after the resolver. A placeholder value rebuilt
// without the original syntax context then refers to a different (global)
// variable, and the minifier renames or drops the local without updating it,
// so t`${{ year }}` throws "year is not defined" at runtime.
#[test]
fn shorthand_labels_keep_the_local_binding() {
    let source = r#"
        import { t } from "@lingui/core/macro";
        import { Trans } from "@lingui/react/macro";

        function Footer() {
            const year = 2026;
            return [t`© ${{ year }} Example`, <Trans>© {{ year }} Example</Trans>];
        }
    "#;

    let cm: Lrc<SourceMap> = Default::default();
    let comments = SingleThreadedComments::default();

    GLOBALS.set(&Globals::new(), || {
        let fm = cm.new_source_file(
            FileName::Real("input.tsx".into()).into(),
            source.to_string(),
        );
        let syntax = Syntax::Typescript(TsSyntax {
            tsx: true,
            ..Default::default()
        });
        let program = Parser::new(syntax, StringInput::from(&*fm), Some(&comments))
            .parse_program()
            .expect("parse");

        let program = program
            .apply(resolver(Mark::new(), Mark::new(), true))
            .apply(fold_pass(lingui_macro::LinguiMacroFolder::new(
                Default::default(),
                Some(comments.clone()),
                cm.clone() as Lrc<dyn swc_core::common::SourceMapper>,
            )));

        let mut collector = CollectContexts {
            name: "year",
            contexts: HashSet::new(),
        };
        program.visit_with(&mut collector);

        assert_eq!(
            collector.contexts.len(),
            1,
            "every `year` must share the declaration's syntax context, found {:?}",
            collector.contexts
        );
    });
}
