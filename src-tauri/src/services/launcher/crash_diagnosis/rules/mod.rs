//! 崩溃特征规则表
//!
//! 按声明顺序匹配可用证据，顺序决定同类发现的展示优先级。
//! 后备规则仅在尚无发现时执行，是否识别出已知故障由命中规则的 `confirms` 决定。

pub(crate) use super::model::{
    Confidence, Evidence, Finding, FindingKind, FindingRole, LaunchContext,
};
pub(crate) use super::text::{
    evidence_at, find_signal, jars_for_mod, last_exception_line, root_cause,
};

pub(crate) use game_report::{GAME_CRASH_REPORT_MAX_LINES, ParsedCrashReport, parse_crash_report};
pub(crate) use java::rule_java_above_declared;

mod classpath;
mod game_report;
mod java;
mod jvm;
mod mixin;
mod runtime;
mod unknown;

/// 规则能看到的全部输入
pub(crate) struct RuleInput<'a> {
    pub lines: &'a [String],
    pub ctx: &'a LaunchContext,
    /// JVM 自己写下的 hs_err_pid 原文
    pub hs_err: Option<&'a str>,
    /// 游戏自己写下的 crash-reports，已解析
    pub crash_report: Option<&'a ParsedCrashReport>,
}

/// 规则所需的输入类型。缺少对应证据时跳过该规则。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Needs {
    Log,
    HsErr,
    GameReport,
}

impl Needs {
    fn available(self, input: &RuleInput<'_>) -> bool {
        match self {
            Needs::Log => true,
            Needs::HsErr => input.hs_err.is_some(),
            Needs::GameReport => input.crash_report.is_some(),
        }
    }
}

pub(crate) struct Rule {
    /// 稳定的规则标识，用于关联日志中的诊断结果。
    pub name: &'static str,
    pub needs: Needs,
    /// 仅在此前没有任何规则命中时参与匹配。
    pub fallback: bool,
    /// 命中后是否视为已识别故障。仅提取未知异常原文的规则不确认根因。
    pub confirms: bool,
    pub run: fn(&RuleInput<'_>) -> Option<Finding>,
}

static RULES: &[Rule] = &[
    // JVM 自身的崩溃报告优先于应用层日志中的间接症状。
    Rule {
        name: "jvm_crash",
        needs: Needs::HsErr,
        fallback: false,
        confirms: true,
        run: |input| input.hs_err.and_then(jvm::rule_jvm_crash),
    },
    // 加载器自带的 ASM 读不了本次 JDK 时，下面的 mixin / 缺类都只是下游表象
    Rule {
        name: "class_reader_too_old",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| java::rule_class_reader_too_old(input.lines, input.ctx),
    },
    Rule {
        name: "mixin",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| mixin::rule_mixin(input.lines, input.ctx),
    },
    Rule {
        name: "class_version",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| java::rule_class_version(input.lines, input.ctx),
    },
    Rule {
        name: "main_class",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| classpath::rule_main_class_missing(input.lines),
    },
    Rule {
        name: "missing_class",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| classpath::rule_missing_class(input.lines),
    },
    Rule {
        name: "memory",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| runtime::rule_memory(input.lines, input.ctx),
    },
    Rule {
        name: "natives",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| runtime::rule_natives(input.lines),
    },
    Rule {
        name: "security_manager",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| runtime::rule_security_manager(input.lines, input.ctx),
    },
    Rule {
        name: "module_access",
        needs: Needs::Log,
        fallback: false,
        confirms: true,
        run: |input| runtime::rule_module_access(input.lines, input.ctx),
    },
    // stdout 没特征时，游戏自己写下的报告比「最后一行异常」可靠
    Rule {
        name: "game_crash_report",
        needs: Needs::GameReport,
        fallback: true,
        confirms: true,
        run: |input| {
            input
                .crash_report
                .and_then(game_report::rule_game_crash_report)
        },
    },
    Rule {
        name: "unknown",
        needs: Needs::Log,
        fallback: true,
        confirms: false,
        run: |input| unknown::rule_unknown(input.lines),
    },
];

/// 规则匹配结果及其识别状态。
pub(crate) struct RuleOutcome {
    pub findings: Vec<Finding>,
    /// 是否有实打实的判据命中；只有兜底规则命中时仍算「未识别」
    pub recognized: bool,
}

/// 汇总按优先级排列的发现，必要时以游戏报告中明确的依赖缺失信息替换弱证据。
pub(crate) fn collect_findings(input: &RuleInput<'_>) -> RuleOutcome {
    let mut outcome = RuleOutcome {
        findings: Vec::new(),
        recognized: false,
    };

    for rule in RULES {
        if rule.fallback && !outcome.findings.is_empty() {
            continue;
        }
        if !rule.needs.available(input) {
            continue;
        }
        if let Some(finding) = (rule.run)(input) {
            log::debug!("崩溃诊断命中规则 {}", rule.name);
            if rule.confirms {
                outcome.recognized = true;
            }
            outcome.findings.push(finding);
        }
    }

    // 日志中的非致命 mixin 警告或可选类探测不能盖过游戏报告里的直接原因。
    if outcome
        .findings
        .iter()
        .all(|f| matches!(f.kind, FindingKind::Mixin | FindingKind::MissingClass))
        && let Some(report) = input.crash_report
        && report.missing_dependency().is_some()
        && let Some(finding) = game_report::rule_game_crash_report(report)
    {
        outcome.findings = vec![finding];
        outcome.recognized = true;
    }
    outcome
}

#[cfg(test)]
pub(crate) fn rule_names() -> Vec<&'static str> {
    RULES.iter().map(|rule| rule.name).collect()
}
