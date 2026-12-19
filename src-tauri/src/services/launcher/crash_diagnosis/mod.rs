//! 崩溃日志特征诊断
//!
//! 综合进程输出、JVM 错误日志、游戏崩溃报告和启动环境，区分根因与关联症状，
//! 为前端弹窗和纯文本报告生成一致的诊断结果。

mod model;
mod rules;
mod text;

pub use model::*;

use rules::{ParsedCrashReport, RuleInput, collect_findings, rule_java_above_declared};
use text::{context_lines, excerpt_window, plain_text, raw_window};

#[cfg(test)]
pub(crate) use text::RAW_OUTPUT_MAX_LINES;

/// 将可能由工具链故障引发的下游错误标为症状，避免对同一根因给出冲突的修复建议。
fn as_symptom(mut finding: Finding) -> Finding {
    if matches!(
        finding.kind,
        FindingKind::Mixin | FindingKind::MissingClass | FindingKind::ClassVersion
    ) {
        finding.role = FindingRole::Symptom;
        finding.suggestion = "该报错由上面的根因引起，处理根因后会一并消失。".to_string();
    }
    finding
}

pub(super) fn loader_failure(d: &mut CrashDiagnosis, files: Vec<String>) {
    d.recognized = true;
    d.headline = "加载器文件缺失或损坏".into();
    d.suggested_java = None;
    d.findings
        .retain(|f| !matches!(f.kind, FindingKind::Unknown));
    for f in &mut d.findings {
        if matches!(f.kind, FindingKind::Mixin | FindingKind::MissingClass) {
            f.role = FindingRole::Symptom;
        }
    }
    d.findings.insert(
        0,
        Finding {
            kind: FindingKind::MissingClass,
            role: FindingRole::Root,
            confidence: Confidence::High,
            summary: d.headline.clone(),
            conclusion: "检测到 Forge 系加载器安装产物异常，可能导致后续 Mixin 或缺类错误。".into(),
            culprit_label: "加载器文件",
            culprits: files,
            evidence: vec![],
            suggestion: "请先修复实例，再检查模组兼容性。".into(),
        },
    );
    d.report_text = plain_text(
        d.exit_code,
        &d.headline,
        &d.findings,
        &d.context,
        &d.raw_output,
    );
}
#[test]
fn broken_loader_precedes_mixin() {
    let mut d = diagnose(
        Some(1),
        &["Mixin apply failed".into()],
        &Default::default(),
        None,
    );
    loader_failure(&mut d, vec!["forge-client.jar".into()]);
    assert!(d.report_text.contains("forge-client.jar"));
    assert!(d.headline.contains("加载器"));
}

/// 在没有游戏崩溃报告时，仅根据启动上下文、进程输出和可选的 JVM 错误日志诊断。
pub fn diagnose(
    exit_code: Option<i32>,
    lines: &[String],
    ctx: &LaunchContext,
    hs_err: Option<&str>,
) -> CrashDiagnosis {
    diagnose_with_crash_report(exit_code, lines, ctx, hs_err, None)
}

/// 生成本次运行的诊断。未识别出已知特征时仍保留可供排查的原始证据。
/// 标题优先采用首条根因摘要，缺少根因时才回退到第一条发现。
pub fn diagnose_with_crash_report(
    exit_code: Option<i32>,
    lines: &[String],
    ctx: &LaunchContext,
    hs_err: Option<&str>,
    crash_report: Option<CrashReportEvidence<'_>>,
) -> CrashDiagnosis {
    let parsed_report = crash_report
        .as_ref()
        .map(|report| rules::parse_crash_report(report.text));

    let outcome = collect_findings(&RuleInput {
        lines,
        ctx,
        hs_err,
        crash_report: parsed_report.as_ref(),
    });
    let mut findings = outcome.findings;
    let recognized = outcome.recognized;

    // 工具链无法读取字节码时，后续的 Mixin 或缺类错误可能是连锁反应。
    let toolchain_root = findings
        .iter()
        .any(|f| f.kind == FindingKind::ClassReaderTooOld);
    // 已有直接指向 Java 版本的证据时，跳过基于版本声明的较弱推断。
    let java_already_named = findings.iter().any(|f| f.kind == FindingKind::JavaVersion);
    if toolchain_root {
        findings = findings.into_iter().map(as_symptom).collect();
    } else if !java_already_named && let Some(f) = rule_java_above_declared(ctx) {
        findings.push(f);
    }

    let headline = if recognized {
        findings
            .iter()
            .find(|f| f.role == FindingRole::Root)
            .or_else(|| findings.first())
            .map(|f| f.summary.clone())
            .unwrap_or_default()
    } else {
        "未识别出已知的崩溃特征".to_string()
    };

    let mut context = context_lines(ctx);
    if let Some(report) = &crash_report {
        if let Some(description) = parsed_report
            .as_ref()
            .and_then(ParsedCrashReport::description_text)
        {
            context.push(ContextLine {
                label: "崩溃阶段".to_string(),
                value: description.to_string(),
            });
        }
        context.push(ContextLine {
            label: "崩溃报告".to_string(),
            value: report.path.to_string(),
        });
    }
    let excerpt = excerpt_window(lines, &findings);

    let mut raw_output = raw_window(lines);
    if let Some(hs) = hs_err {
        raw_output.push_str("\n\n--- JVM 崩溃日志 (hs_err_pid) ---\n");
        raw_output.push_str(hs);
    }
    if let Some(report) = &crash_report {
        let total = report.text.lines().count();
        let mut body = report
            .text
            .lines()
            .take(rules::GAME_CRASH_REPORT_MAX_LINES)
            .collect::<Vec<_>>()
            .join("\n");
        if total > rules::GAME_CRASH_REPORT_MAX_LINES {
            body.push_str(&format!(
                "\n… 其余 {} 行见原文件",
                total - rules::GAME_CRASH_REPORT_MAX_LINES
            ));
        }
        raw_output.push_str(&format!("\n\n--- 游戏崩溃报告 ({}) ---\n", report.path));
        raw_output.push_str(&body);
    }

    let report_text = plain_text(exit_code, &headline, &findings, &context, &raw_output);

    CrashDiagnosis {
        exit_code,
        headline,
        recognized,
        findings,
        context,
        excerpt,
        raw_output,
        report_text,
        instance: ctx.version_id.clone(),
        suggested_java: None,
    }
}

#[cfg(test)]
mod tests;
