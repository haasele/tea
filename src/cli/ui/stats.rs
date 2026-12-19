//! Data gathered around a compile, and the small formatting helpers the UI
//! needs. Nothing here touches the terminal, so the renderers and the command
//! pipelines can be tested independently.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use hydro_ir::{
    ClassAttr, CompClause, CompTarget, DeleteTarget, Expr, ExprKind, Handler, Program, Stmt,
    StmtKind, TemplateInterpolation, UnpackTarget,
};

/// Counts derived from the typed IR. The frontend does not expose per-phase
/// counters, so these are the numbers the public `Program` contract carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProgramStats {
    pub(crate) functions: u64,
    pub(crate) classes: u64,
    pub(crate) modules: u64,
    pub(crate) ir_nodes: u64,
}

impl ProgramStats {
    pub(crate) fn compute(program: &Program) -> ProgramStats {
        let mut classes = 0u64;
        let mut ir_nodes = 0u64;
        for function in &program.functions {
            for parameter in &function.params {
                if let Some(default) = &parameter.default_expr {
                    walk_expr(default, &mut ir_nodes, &mut classes);
                }
            }
            for statement in &function.body {
                walk_stmt(statement, &mut ir_nodes, &mut classes);
            }
        }
        let module_bodies = program.initializers.len() as u64 + 1;
        ProgramStats {
            functions: (program.functions.len() as u64).saturating_sub(module_bodies),
            classes,
            modules: module_bodies,
            ir_nodes,
        }
    }
}

/// Source files, lines and bytes. Entry source text is already in memory; the
/// imported user modules that resolve next to the entry are read again so the
/// total reflects real files. Imported stdlib/site-packages modules are counted
/// by `ProgramStats::modules` instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SourceStats {
    pub(crate) files: u64,
    pub(crate) lines: u64,
    pub(crate) bytes: u64,
}

pub(crate) fn source_stats(entry: &Path, entry_source: &str, program: &Program) -> SourceStats {
    let mut stats = SourceStats {
        files: 1,
        lines: source_lines(entry_source.as_bytes()),
        bytes: entry_source.len() as u64,
    };
    let root = entry
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    for &initializer in &program.initializers {
        let Some(name) = program
            .functions
            .get(initializer as usize)
            .and_then(|function| function.name.strip_suffix(".<module>"))
        else {
            continue;
        };
        let relative: PathBuf = name.split('.').collect();
        let candidates = [
            root.join(&relative).with_extension("hy"),
            root.join(&relative).join("__init__.hy"),
            root.join(&relative).with_extension("py"),
            root.join(&relative).join("__init__.py"),
        ];
        let Some(path) = candidates.into_iter().find(|path| path.is_file()) else {
            continue;
        };
        let Ok(contents) = fs::read(&path) else {
            continue;
        };
        stats.files += 1;
        stats.bytes += contents.len() as u64;
        stats.lines += source_lines(&contents);
    }
    stats
}

/// Number of lines in a source, matching `str::lines` (a final newline does
/// not create an empty last line).
fn source_lines(bytes: &[u8]) -> u64 {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
    if bytes.last() == Some(&b'\n') {
        newlines
    } else {
        newlines + 1
    }
}

/// Everything the final AOT summary needs. Durations are measured around the
/// existing pipeline calls; zero means the phase was skipped (cache hit).
#[derive(Clone, Debug)]
pub(crate) struct BuildReport {
    pub(crate) name: String,
    pub(crate) output: PathBuf,
    pub(crate) sources: SourceStats,
    pub(crate) program: ProgramStats,
    pub(crate) object_bytes: u64,
    pub(crate) binary_bytes: u64,
    pub(crate) read: Duration,
    pub(crate) frontend: Duration,
    pub(crate) codegen: Duration,
    pub(crate) runtime_resolve: Duration,
    pub(crate) link: Duration,
    pub(crate) total: Duration,
    pub(crate) runtime: PathBuf,
    pub(crate) runtime_bytes: u64,
    pub(crate) runtime_id: String,
    pub(crate) compiler: String,
    pub(crate) threads: usize,
    pub(crate) peak_rss: Option<u64>,
    pub(crate) flavor: Option<String>,
    pub(crate) hot_functions: u64,
    pub(crate) cache: CacheState,
    pub(crate) cached: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CacheState {
    Hit,
    Miss,
    Off,
    Unavailable,
}

impl CacheState {
    pub(crate) fn label(self) -> &'static str {
        match self {
            CacheState::Hit => "cache hit",
            CacheState::Miss => "cache miss",
            CacheState::Off => "cache off",
            CacheState::Unavailable => "cache unavailable",
        }
    }
}

/// Peak resident set size of this process, from `/proc/self/status` (Linux).
pub(crate) fn peak_rss_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kib = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kib.saturating_mul(1024))
}

/// Cheap identity of the runtime archive for the summary: size and mtime.
pub(crate) fn runtime_fingerprint(path: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    if let Ok(metadata) = fs::metadata(path) {
        metadata.len().hash(&mut hasher);
        if let Ok(modified) = metadata.modified() {
            if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                duration.as_nanos().hash(&mut hasher);
            }
        }
    } else {
        path.hash(&mut hasher);
    }
    format!("{:08x}", hasher.finish() & 0xffff_ffff)
}

pub(crate) fn file_len(path: &Path) -> u64 {
    fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0)
}

/// `1,204` for counters, because nerdy numbers deserve separators.
pub(crate) fn count(value: u64) -> String {
    let text = value.to_string();
    let mut out = String::with_capacity(text.len() + text.len() / 3);
    let remainder = text.len() % 3;
    for (index, character) in text.chars().enumerate() {
        if index > 0 && (index + 3 - remainder).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// Human-readable byte size (binary units).
pub(crate) fn bytes(value: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut scaled = value as f64;
    let mut unit = 0;
    while scaled >= 1024.0 && unit < UNITS.len() - 1 {
        scaled /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value} B")
    } else if scaled < 10.0 {
        format!("{scaled:.1} {}", UNITS[unit])
    } else {
        format!("{scaled:.0} {}", UNITS[unit])
    }
}

/// Compact duration: seconds with two decimals, then milliseconds, then
/// microseconds. Never a bare `0`.
pub(crate) fn duration(value: Duration) -> String {
    let seconds = value.as_secs_f64();
    if seconds >= 1.0 {
        format!("{seconds:.2} s")
    } else if value.as_millis() > 0 {
        format!("{:.1} ms", seconds * 1000.0)
    } else {
        format!("{} us", value.as_micros())
    }
}

/// Per-phase timing table: the first line keeps the dominant phases, the
/// second one the short ones and the total.
pub(crate) fn timing_parts(report: &BuildReport, separator: &str) -> (String, String) {
    let first = format!(
        "frontend {} {separator} codegen {} {separator} link {}",
        duration(report.frontend),
        duration(report.codegen),
        duration(report.link)
    );
    let second = format!(
        "read {} {separator} runtime {} {separator} total {}",
        duration(report.read),
        duration(report.runtime_resolve),
        duration(report.total)
    );
    (first, second)
}

/// Shorten a path from the middle so the summary stays tidy.
pub(crate) fn elide(path: &str, max: usize) -> String {
    let characters: Vec<char> = path.chars().collect();
    if characters.len() <= max || max < 8 {
        return path.to_string();
    }
    let keep = max - 3;
    let head = keep / 2;
    let tail = keep - head;
    let mut out: String = characters[..head].iter().collect();
    out.push_str("...");
    out.extend(characters[characters.len() - tail..].iter());
    out
}

pub(crate) fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    if text.contains('/') || text.contains('\\') || text.starts_with('.') {
        text
    } else {
        format!("./{text}")
    }
}

pub(crate) fn one_line(report: &BuildReport) -> String {
    let cached = if report.cached { ", cached" } else { "" };
    format!(
        "built {} ({}{cached})",
        display_path(&report.output),
        duration(report.total)
    )
}

fn walk_stmt(stmt: &Stmt, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    match &stmt.kind {
        StmtKind::Expr(expr) => walk_expr(expr, nodes, classes),
        StmtKind::Assign { value, .. }
        | StmtKind::CellAssign { value, .. }
        | StmtKind::GlobalSet { value, .. }
        | StmtKind::AugAssign { value, .. }
        | StmtKind::Unpack { value, .. } => walk_expr(value, nodes, classes),
        StmtKind::Closure { .. } => {}
        StmtKind::CellInit { value, .. } | StmtKind::Return(value) | StmtKind::Yield { value } => {
            if let Some(value) = value {
                walk_expr(value, nodes, classes);
            }
        }
        StmtKind::If {
            cond,
            then_body,
            else_body,
        } => {
            walk_expr(cond, nodes, classes);
            walk_stmts(then_body, nodes, classes);
            walk_stmts(else_body, nodes, classes);
        }
        StmtKind::While {
            cond,
            body,
            else_body,
        } => {
            walk_expr(cond, nodes, classes);
            walk_stmts(body, nodes, classes);
            walk_stmts(else_body, nodes, classes);
        }
        StmtKind::ForRange {
            start,
            stop,
            step,
            body,
            else_body,
            ..
        } => {
            walk_expr(start, nodes, classes);
            walk_expr(stop, nodes, classes);
            if let Some(step) = step {
                walk_expr(step, nodes, classes);
            }
            walk_stmts(body, nodes, classes);
            walk_stmts(else_body, nodes, classes);
        }
        StmtKind::ForEach {
            iterable,
            body,
            else_body,
            ..
        } => {
            walk_expr(iterable, nodes, classes);
            walk_stmts(body, nodes, classes);
            walk_stmts(else_body, nodes, classes);
        }
        StmtKind::SetSubscript {
            object,
            index,
            value,
        } => {
            walk_expr(object, nodes, classes);
            walk_expr(index, nodes, classes);
            walk_expr(value, nodes, classes);
        }
        StmtKind::SetSlice {
            target,
            start,
            stop,
            step,
            value,
        } => {
            walk_expr(target, nodes, classes);
            walk_expr(start, nodes, classes);
            walk_expr(stop, nodes, classes);
            walk_expr(step, nodes, classes);
            walk_expr(value, nodes, classes);
        }
        StmtKind::ClassDef {
            bases,
            metaclass,
            methods,
            attributes,
            ..
        } => {
            *classes += 1;
            for base in bases {
                walk_expr(base, nodes, classes);
            }
            if let Some(metaclass) = metaclass {
                walk_expr(metaclass, nodes, classes);
            }
            *nodes += methods.len() as u64;
            for attribute in attributes {
                walk_class_attr(attribute, nodes, classes);
            }
        }
        StmtKind::SetAttr { object, value, .. } => {
            walk_expr(object, nodes, classes);
            walk_expr(value, nodes, classes);
        }
        StmtKind::Raise { msg, cause, .. } => {
            if let Some(msg) = msg {
                walk_expr(msg, nodes, classes);
            }
            if let Some(cause) = cause {
                walk_expr(cause, nodes, classes);
            }
        }
        StmtKind::Assert { test, msg } => {
            walk_expr(test, nodes, classes);
            if let Some(msg) = msg {
                walk_expr(msg, nodes, classes);
            }
        }
        StmtKind::Delete { targets } => {
            for target in targets {
                walk_delete(target, nodes, classes);
            }
        }
        StmtKind::Try {
            body,
            handlers,
            else_body,
            finally_body,
        }
        | StmtKind::TryStar {
            body,
            handlers,
            else_body,
            finally_body,
        } => {
            walk_stmts(body, nodes, classes);
            for handler in handlers {
                walk_handler(handler, nodes, classes);
            }
            walk_stmts(else_body, nodes, classes);
            walk_stmts(finally_body, nodes, classes);
        }
        StmtKind::Break | StmtKind::Continue | StmtKind::Pass => {}
    }
}

fn walk_stmts(stmts: &[Stmt], nodes: &mut u64, classes: &mut u64) {
    for stmt in stmts {
        walk_stmt(stmt, nodes, classes);
    }
}

fn walk_class_attr(attr: &ClassAttr, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    walk_expr(&attr.value, nodes, classes);
}

fn walk_handler(handler: &Handler, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    if let Some(expr) = &handler.exc_expr {
        walk_expr(expr, nodes, classes);
    }
    walk_stmts(&handler.body, nodes, classes);
}

fn walk_delete(target: &DeleteTarget, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    match target {
        DeleteTarget::Name(_) | DeleteTarget::Cell(_) | DeleteTarget::Global { .. } => {}
        DeleteTarget::Attr { object, .. } => walk_expr(object, nodes, classes),
        DeleteTarget::Subscript { object, index } => {
            walk_expr(object, nodes, classes);
            walk_expr(index, nodes, classes);
        }
        DeleteTarget::Slice {
            object,
            start,
            stop,
            step,
        } => {
            walk_expr(object, nodes, classes);
            walk_expr(start, nodes, classes);
            walk_expr(stop, nodes, classes);
            walk_expr(step, nodes, classes);
        }
    }
}

fn walk_unpack(target: &UnpackTarget, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    match target {
        UnpackTarget::Name(_) | UnpackTarget::Cell(_) | UnpackTarget::Global { .. } => {}
        UnpackTarget::Star(inner) => walk_unpack(inner, nodes, classes),
        UnpackTarget::Attr { object, .. } => walk_expr(object, nodes, classes),
        UnpackTarget::Subscript { object, index } => {
            walk_expr(object, nodes, classes);
            walk_expr(index, nodes, classes);
        }
        UnpackTarget::Nested(targets) => {
            for target in targets {
                walk_unpack(target, nodes, classes);
            }
        }
    }
}

fn walk_clause(clause: &CompClause, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    match &clause.target {
        CompTarget::Name(_) => {}
        CompTarget::Unpack(targets) => {
            for target in targets {
                walk_unpack(target, nodes, classes);
            }
        }
    }
    walk_expr(&clause.iterable, nodes, classes);
    for condition in &clause.conditions {
        walk_expr(condition, nodes, classes);
    }
}

fn walk_template(interpolation: &TemplateInterpolation, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    walk_expr(&interpolation.value, nodes, classes);
    if let Some(spec) = &interpolation.format_spec {
        walk_expr(spec, nodes, classes);
    }
}

fn walk_optional(expr: &Option<Box<Expr>>, nodes: &mut u64, classes: &mut u64) {
    if let Some(expr) = expr {
        walk_expr(expr, nodes, classes);
    }
}

fn walk_expr(expr: &Expr, nodes: &mut u64, classes: &mut u64) {
    *nodes += 1;
    match &expr.kind {
        ExprKind::Const(_)
        | ExprKind::Local(_)
        | ExprKind::CellGet(_)
        | ExprKind::FunctionRef(_)
        | ExprKind::BuiltinRef(_)
        | ExprKind::ExceptionClass(_)
        | ExprKind::ModuleRef { .. }
        | ExprKind::ExtensionModuleRef { .. }
        | ExprKind::DeferredImport { .. }
        | ExprKind::ModuleAttr { .. }
        | ExprKind::GlobalGet { .. }
        | ExprKind::ExtensionAttr { .. } => {}
        ExprKind::CellSet { value, .. } | ExprKind::NamedExpr { value, .. } => {
            walk_expr(value, nodes, classes)
        }
        ExprKind::GlobalSet { value, .. } => walk_expr(value, nodes, classes),
        ExprKind::StrBuilderNew { init } => walk_expr(init, nodes, classes),
        ExprKind::StrBuilderAppend { builder, value } => {
            walk_expr(builder, nodes, classes);
            walk_expr(value, nodes, classes);
        }
        ExprKind::StrBuilderFinish { builder } => walk_expr(builder, nodes, classes),
        ExprKind::Bin { lhs, rhs, .. } | ExprKind::BoolOp { lhs, rhs, .. } => {
            walk_expr(lhs, nodes, classes);
            walk_expr(rhs, nodes, classes);
        }
        ExprKind::Un { operand, .. } => walk_expr(operand, nodes, classes),
        ExprKind::IfExp { test, then, orelse } => {
            walk_expr(test, nodes, classes);
            walk_expr(then, nodes, classes);
            walk_expr(orelse, nodes, classes);
        }
        ExprKind::List(items) | ExprKind::Tuple(items) | ExprKind::Set(items) => {
            for item in items {
                walk_expr(item, nodes, classes);
            }
        }
        ExprKind::Dict(pairs) => {
            for (key, value) in pairs {
                walk_expr(key, nodes, classes);
                walk_expr(value, nodes, classes);
            }
        }
        ExprKind::Subscript { object, index } => {
            walk_expr(object, nodes, classes);
            walk_expr(index, nodes, classes);
        }
        ExprKind::Slice {
            object,
            start,
            stop,
            step,
        } => {
            walk_expr(object, nodes, classes);
            walk_optional(start, nodes, classes);
            walk_optional(stop, nodes, classes);
            walk_optional(step, nodes, classes);
        }
        ExprKind::ModuleCall { args, keywords, .. } => {
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
            for (_, value) in keywords {
                walk_expr(value, nodes, classes);
            }
        }
        ExprKind::GetAttr { object, .. } => walk_expr(object, nodes, classes),
        ExprKind::IndirectCall { callee, args, star } => {
            walk_expr(callee, nodes, classes);
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
            walk_optional(star, nodes, classes);
        }
        ExprKind::ListComp { element, clauses } | ExprKind::SetComp { element, clauses } => {
            walk_expr(element, nodes, classes);
            for clause in clauses {
                walk_clause(clause, nodes, classes);
            }
        }
        ExprKind::DictComp {
            key,
            value,
            clauses,
        } => {
            walk_expr(key, nodes, classes);
            walk_expr(value, nodes, classes);
            for clause in clauses {
                walk_clause(clause, nodes, classes);
            }
        }
        ExprKind::MethodCall {
            object,
            args,
            star,
            keywords,
            double_star,
            ..
        } => {
            walk_expr(object, nodes, classes);
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
            walk_optional(star, nodes, classes);
            for (_, value) in keywords {
                walk_expr(value, nodes, classes);
            }
            walk_optional(double_star, nodes, classes);
        }
        ExprKind::Call { args, .. } => {
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
        }
        ExprKind::CallKw {
            callee,
            args,
            keywords,
        } => {
            walk_expr(callee, nodes, classes);
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
            for (_, value) in keywords {
                walk_expr(value, nodes, classes);
            }
        }
        ExprKind::CallFull {
            callee,
            args,
            star,
            keywords,
            double_star,
        } => {
            walk_expr(callee, nodes, classes);
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
            walk_optional(star, nodes, classes);
            for (_, value) in keywords {
                walk_expr(value, nodes, classes);
            }
            walk_optional(double_star, nodes, classes);
        }
        ExprKind::ClassCall {
            class,
            args,
            dynamic_kwargs,
            ..
        } => {
            walk_expr(class, nodes, classes);
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
            walk_optional(dynamic_kwargs, nodes, classes);
        }
        ExprKind::DeferredCall { callee, args } => {
            if let Some(callee) = callee {
                walk_expr(callee, nodes, classes);
            }
            for arg in args {
                walk_expr(arg, nodes, classes);
            }
        }
        ExprKind::Await { value } | ExprKind::YieldFrom { value } => {
            walk_expr(value, nodes, classes)
        }
        ExprKind::Yield { value } => walk_optional(value, nodes, classes),
        ExprKind::Template { interpolations, .. } => {
            for interpolation in interpolations {
                walk_template(interpolation, nodes, classes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydro_ir::{Function, Type};

    fn function(name: &str, body: Vec<Stmt>) -> Function {
        Function {
            name: name.to_string(),
            params: Vec::new(),
            capture_count: 0,
            ret_ty: Type::None,
            locals: Vec::new(),
            body,
            is_async: false,
            is_generator: false,
        }
    }

    #[test]
    fn counts_functions_classes_modules_and_ir_nodes() {
        let class = Stmt::new(
            StmtKind::ClassDef {
                target: 0,
                name: "C".to_string(),
                bases: Vec::new(),
                metaclass: None,
                methods: Vec::new(),
                attributes: vec![ClassAttr {
                    name: "x".to_string(),
                    value: Expr::new(ExprKind::Const(hydro_ir::Const::Int(1)), Type::Int, 2),
                }],
            },
            2,
        );
        let call = Stmt::new(
            StmtKind::Expr(Expr::new(
                ExprKind::Call {
                    callee: hydro_ir::Callee::Function(1),
                    args: vec![Expr::new(ExprKind::Local(0), Type::Int, 3)],
                },
                Type::None,
                3,
            )),
            3,
        );
        let program = Program {
            source_name: "test.py".to_string(),
            functions: vec![
                function("<module>", vec![class]),
                function("f", vec![call]),
                function("pkg.mod.<module>", Vec::new()),
            ],
            main: 0,
            initializers: vec![2],
        };
        let stats = ProgramStats::compute(&program);
        assert_eq!(stats.functions, 1);
        assert_eq!(stats.classes, 1);
        assert_eq!(stats.modules, 2);
        assert!(stats.ir_nodes >= 6, "{stats:?}");
    }

    #[test]
    fn formats_counts_sizes_and_durations() {
        assert_eq!(count(1_204_000), "1,204,000");
        assert_eq!(count(42), "42");
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(2048), "2.0 KiB");
        assert_eq!(bytes(3 * 1024 * 1024), "3.0 MiB");
        assert_eq!(duration(Duration::from_micros(834)), "834 us");
        assert_eq!(duration(Duration::from_millis(12)), "12.0 ms");
        assert_eq!(duration(Duration::from_millis(1840)), "1.84 s");
    }

    #[test]
    fn elides_paths_from_the_middle() {
        assert_eq!(elide("/tmp/a.py", 20), "/tmp/a.py");
        let text = elide("/very/long/path/to/some/file.py", 20);
        assert_eq!(text.chars().count(), 20);
        assert!(text.starts_with("/very"));
        assert!(text.ends_with("file.py"));
    }

    #[test]
    fn one_line_mentions_output_and_duration() {
        let report = BuildReport {
            name: "hello".to_string(),
            output: PathBuf::from("hello"),
            sources: SourceStats::default(),
            program: ProgramStats::default(),
            object_bytes: 0,
            binary_bytes: 0,
            read: Duration::ZERO,
            frontend: Duration::ZERO,
            codegen: Duration::ZERO,
            runtime_resolve: Duration::ZERO,
            link: Duration::ZERO,
            total: Duration::from_millis(1840),
            runtime: PathBuf::new(),
            runtime_bytes: 0,
            runtime_id: String::new(),
            compiler: "cc".to_string(),
            threads: 1,
            peak_rss: None,
            flavor: None,
            hot_functions: 0,
            cache: CacheState::Miss,
            cached: false,
        };
        assert_eq!(one_line(&report), "built ./hello (1.84 s)");
    }
}
