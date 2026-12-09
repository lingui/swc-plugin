use crate::message_extractor_visitor::{ExtractionResult, MessageExtractorVisitor};
use data_encoding::BASE64;
use lingui_macro::{DescriptorFields, LinguiJsOptions, LinguiMacroFolder, LinguiOptions};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use swc_core::common::errors::{DiagnosticBuilder, Emitter, Handler, HandlerFlags, HANDLER};
use swc_core::common::{Globals, Mark, Span, GLOBALS};
use swc_core::ecma::transforms::base::resolver;
use swc_core::{
    common::{
        comments::{Comments, SingleThreadedComments},
        sync::Lrc,
        FileName, SourceMap,
    },
    ecma::{
        ast::*,
        parser::{EsSyntax, Parser, StringInput, Syntax, TsSyntax},
        visit::VisitWith,
    },
};
use swc_sourcemap as sourcemap;

/// Extract inline source map from source code
/// Looks for sourceMappingURL comments with inline base64 data
pub fn extract_inline_sourcemap(source_code: &str) -> Option<sourcemap::SourceMap> {
    // Look for sourceMappingURL comment (typically at the end of the file)
    let source_mapping_prefix = "sourceMappingURL=";

    // Search for the comment in the source code
    if let Some(idx) = source_code.rfind(source_mapping_prefix) {
        let url_part = &source_code[idx + source_mapping_prefix.len()..];

        // Find the end of the URL (typically end of line or end of file)
        let url = url_part.lines().next().unwrap_or(url_part).trim();

        // Check if it's an inline base64 data URL
        if url.starts_with("data:application/json;base64,") {
            // Extract the base64 content
            if let Some(base64_start) = url.find("base64,") {
                let base64_content = &url[base64_start + "base64,".len()..].trim();

                // Decode base64
                if let Ok(decoded) = BASE64.decode(base64_content.as_bytes()) {
                    // Parse the source map
                    if let Ok(source_map) = sourcemap::SourceMap::from_slice(&decoded) {
                        return Some(source_map);
                    }
                }
            }
        }
    }

    None
}

struct CollectedDiagnostic {
    is_error: bool,
    span: Option<Span>,
    message: String,
}

/// Collects the macro's errors and warnings, which would otherwise panic without a handler
struct DiagnosticCollector {
    diagnostics: Arc<Mutex<Vec<CollectedDiagnostic>>>,
}

impl Emitter for DiagnosticCollector {
    fn emit(&mut self, db: &mut DiagnosticBuilder<'_>) {
        let mut message: String = db.message.iter().map(|m| m.0.as_str()).collect();
        for child in &db.children {
            message.push('\n');
            message.extend(child.message.iter().map(|m| m.0.as_str()));
        }

        self.diagnostics.lock().unwrap().push(CollectedDiagnostic {
            is_error: db.is_error(),
            span: db.span.primary_span().filter(|span| !span.is_dummy()),
            message,
        });
    }
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExtractorOptions {
    pub parser: Option<Syntax>,
    #[serde(default, rename = "macro")]
    pub macro_options: Option<LinguiJsOptions>,
}

pub fn detect_parser_config(filename: &str, user_config: Option<Syntax>) -> Syntax {
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let detected_jsx = matches!(ext.as_str(), "tsx" | "jsx");
    let detected_is_typescript = matches!(ext.as_str(), "tsx" | "ts" | "mts" | "cts");

    match user_config {
        Some(Syntax::Typescript(ts)) => Syntax::Typescript(TsSyntax {
            tsx: ts.tsx || detected_jsx,
            ..ts
        }),
        Some(Syntax::Es(es)) => Syntax::Es(EsSyntax {
            jsx: es.jsx || detected_jsx,
            ..es
        }),
        // Decorators are common enough (Angular, NestJS, MobX, TypeORM) that a
        // file using them should not fail to parse out of the box.
        None if detected_is_typescript => Syntax::Typescript(TsSyntax {
            tsx: detected_jsx,
            decorators: true,
            ..Default::default()
        }),
        None => Syntax::Es(EsSyntax {
            jsx: detected_jsx,
            decorators: true,
            ..Default::default()
        }),
    }
}

/// Extract messages from source code
pub fn extract_messages(
    source_code: &str,
    filename: &str,
    options: &ExtractorOptions,
) -> Result<ExtractionResult, Box<dyn std::error::Error>> {
    let source_map = Lrc::new(SourceMap::default());

    let syntax = detect_parser_config(filename, options.parser);

    let source_file = source_map.new_source_file(
        Lrc::new(FileName::Custom(filename.to_string())),
        source_code.to_string(),
    );

    let comments = SingleThreadedComments::default();

    let mut parser = Parser::new(syntax, StringInput::from(&*source_file), Some(&comments));

    let module = parser
        .parse_module()
        .map_err(|e| format!("Parse error: {e:?}"))?;

    let program = Program::Module(module);

    // Extract inline source map if present
    let inline_source_map = extract_inline_sourcemap(source_code);

    // Extract messages directly from parsed module
    let mut extractor_visitor = MessageExtractorVisitor::new(
        source_map.clone(),
        &comments as &dyn Comments,
        inline_source_map,
    );

    let lingui_options = match options.macro_options.clone() {
        Some(opts) => {
            let mut lingui_opts = opts.into_options("");
            lingui_opts.descriptor_fields = DescriptorFields::All;
            lingui_opts
        }
        None => LinguiOptions {
            descriptor_fields: DescriptorFields::All,
            ..Default::default()
        },
    };

    let lingui_macro = LinguiMacroFolder::new(
        lingui_options,
        Some(&comments as &dyn Comments),
        source_map.clone(),
    );

    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let handler = Handler::with_emitter_and_flags(
        Box::new(DiagnosticCollector {
            diagnostics: diagnostics.clone(),
        }),
        HandlerFlags {
            can_emit_warnings: true,
            ..Default::default()
        },
    );

    let globals = Globals::default();

    GLOBALS.set(&globals, || {
        HANDLER.set(&handler, || {
            let unresolved_mark = Mark::new();
            let top_level_mark = Mark::new();

            program
                .apply(&mut resolver(
                    unresolved_mark,
                    top_level_mark,
                    syntax.typescript(),
                ))
                .apply(swc_core::ecma::visit::fold_pass(lingui_macro))
                .visit_with(&mut extractor_visitor);
        })
    });

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    for diagnostic in diagnostics.lock().unwrap().drain(..) {
        let message = match diagnostic.span {
            Some(span) => {
                let loc = source_map.lookup_char_pos(span.lo);
                format!(
                    "{}:{}:{}: {}",
                    loc.file.name,
                    loc.line,
                    loc.col_display + 1,
                    diagnostic.message
                )
            }
            None => format!("{filename}: {}", diagnostic.message),
        };

        if diagnostic.is_error {
            errors.push(message);
        } else {
            warnings.push(message);
        }
    }

    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }

    warnings.extend(extractor_visitor.warnings);

    Ok(ExtractionResult {
        messages: extractor_visitor.messages,
        warnings,
    })
}
