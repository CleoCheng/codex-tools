import {
  formatFullDate,
  formatShortDateTime,
} from "../../utils/dateFormatting.ts";
import type {
  AccountFingerprintSummary,
  AccountSentinelAlert,
  FingerprintProbeModelOption,
  ModelFingerprintProbe,
} from "../../types/app";
import type { AccountStatus, UiCopy } from "./types";

export const DEFAULT_FINGERPRINT_PROBE_MODELS: readonly string[] = [
  "gpt-6.3-astra",
  "gpt-6.2-sol",
];

export const FALLBACK_FINGERPRINT_PROBE_MODEL_OPTIONS: readonly FingerprintProbeModelOption[] =
  [
    { id: "gpt-6.3-astra", displayName: "gpt-6.3-astra", inDetectorBank: true },
    { id: "gpt-6.2-sol", displayName: "gpt-6.2-sol", inDetectorBank: true },
    { id: "gpt-6.2-astra", displayName: "gpt-6.2-astra", inDetectorBank: true },
    { id: "gpt-6-astra", displayName: "gpt-6-astra", inDetectorBank: true },
    { id: "gpt-6.1-sol", displayName: "gpt-6.1-sol", inDetectorBank: true },
    { id: "gpt-6.1-terra", displayName: "gpt-6.1-terra", inDetectorBank: true },
    { id: "gpt-6-sol", displayName: "gpt-6-sol", inDetectorBank: true },
    { id: "gpt-6-luna", displayName: "gpt-6-luna", inDetectorBank: true },
    { id: "gpt-5.6-sol", displayName: "gpt-5.6-sol", inDetectorBank: true },
    { id: "gpt-5.6-terra", displayName: "gpt-5.6-terra", inDetectorBank: true },
    { id: "gpt-5.6-luna", displayName: "gpt-5.6-luna", inDetectorBank: true },
    { id: "gpt-5.5", displayName: "gpt-5.5", inDetectorBank: true },
    { id: "gpt-5.4", displayName: "gpt-5.4", inDetectorBank: true },
    { id: "gpt-4o", displayName: "gpt-4o", inDetectorBank: true },
  ];

export function resolveSummaryProbes(
  fingerprint: AccountFingerprintSummary | null | undefined,
): ModelFingerprintProbe[] {
  if (!fingerprint) return [];
  if (fingerprint.probes && fingerprint.probes.length > 0) {
    return fingerprint.probes;
  }
  return [fingerprint.sol, fingerprint.astra].filter(
    (item): item is ModelFingerprintProbe => Boolean(item),
  );
}

export function getUiCopy(locale: string): UiCopy {
  if (locale === "zh-CN") {
    return {
      searchPlaceholder: "搜索账号 / 邮箱",
      allStatuses: "全部状态",
      allPlans: "所有套餐",
      proxyEnabled: "反代开启",
      statusUsing: "使用中",
      statusAvailable: "可用",
      statusLow: "即将耗尽",
      statusExhausted: "已耗尽",
      statusIssue: "异常账号",
      issueFallbackReason: "查看账号授权和用量状态",
      tokenUsageTitle: "Token 使用量",
      tokenUsageError: "Token 用量读取失败",
      detailsTitle: "详情",
      usageOverview: "使用概览",
      fiveHourUsage: "5 小时额度",
      weekUsage: "每周额度",
      remainingSuffix: (value) => `剩余 ${value}`,
      resetTime: "重置时间",
      resetCreditsTitle: "重置卡",
      resetCreditsAvailable: (count) =>
        count === null ? "可用数量未知" : `可用 ${count} 张`,
      resetCreditsExpiresAt: "过期时间（系统本地时间）",
      resetCreditsExpand: (hiddenCount) => `展开 ${hiddenCount} 张`,
      resetCreditsCollapse: "收起",
      planType: "套餐类型",
      recentSwitches: "最近切换记录",
      switchRecordAction: "切换到此账号",
      noSwitchRecords: "暂无切换记录",
      fromPrefix: "从",
      quickActions: "快捷操作",
      reauthorize: "重新登录",
      warmup: "激活 5h 窗口",
      warming: "预热中",
      exportAccount: "导出账号",
      exportAll: "全部导出",
      deleteAccount: "删除账号",
      switchAccount: "切换",
      edit: "编辑",
      save: "保存",
      cancel: "取消",
      noMatchesTitle: "没有匹配账号",
      noMatchesDescription: "调整搜索或筛选条件后再查看列表。",
      emptyValue: "--",
      filterEnabled: "已启用",
      filterDisabled: "已停用",
      filterNormal: "未降智",
      filterDegraded: "已降智",
      stateEnabled: "已启用",
      stateDisabled: "已停用",
      fingerprintNormal: "未降智",
      fingerprintDegraded: "已降智",
      fingerprintFallback: "兜底",
      fingerprintUncertain: "置信度不足",
      fingerprintUntested: "测指纹",
      fingerprintSkipped: "已跳过",
      fingerprintProbing: "检测中...",
      fingerprintError: "检测失败",
      fingerprintAction: "检测模型指纹",
      fingerprintSectionTitle: "模型指纹检测",
      fingerprintTargetModel: "目标模型",
      fingerprintDetectedModel: "实际指纹",
      fingerprintConfidence: "置信度",
      fingerprintTtft: "首字延迟",
      fingerprintCheckedAt: "检测时间",
      fingerprintCheckedPrefix: "测于",
      fingerprintEmpty: (models) =>
        `尚未检测：${models.map((m) => shortModelTag(m) || m).join(" / ")} (low)`,
      fingerprintConfigureModels: "配置模型",
      fingerprintProbeModelsLabel: "检测模型",
      fingerprintFallbackModelsLabel: "兜底模型（不停用）",
      fingerprintCustomModelPlaceholder: "自定义模型 ID",
      fingerprintAddModel: "添加",
      fingerprintResetDefault: "恢复默认",
      fingerprintClearModels: "清空",
      fingerprintNotInBank: "未内置",
      fingerprintNextRecovery: "下次恢复探针",
      fingerprintAutoDisabledHint:
        "检测到降智后已自动关闭启用状态，自动切换与反代均会跳过该账号。",
      fingerprintSoftDegraded: "思考骤降",
      fingerprintLongContextSoftDegraded: "长文本降权",
      fingerprintEffortMismatch: "重推理降权",
      fingerprintModelMismatch: "模型失配",
      fingerprintAlertUntilPrefix: "降权至",
      fingerprintClearAlertAction: "解除临时降权",
      enableToggleLabel: "启用",
    };
  }

  return {
    searchPlaceholder: "Search account / email",
    allStatuses: "All statuses",
    allPlans: "All plans",
    proxyEnabled: "Proxy enabled",
    statusUsing: "In use",
    statusAvailable: "Available",
    statusLow: "Low quota",
    statusExhausted: "Exhausted",
    statusIssue: "Needs attention",
    issueFallbackReason: "Check account auth and usage state",
    tokenUsageTitle: "Token usage",
    tokenUsageError: "Token usage unavailable",
    detailsTitle: "Details",
    usageOverview: "Usage overview",
    fiveHourUsage: "5-hour quota",
    weekUsage: "Weekly quota",
    remainingSuffix: (value) => `${value} remaining`,
    resetTime: "Reset time",
    resetCreditsTitle: "Reset cards",
    resetCreditsAvailable: (count) =>
      count === null ? "Available count unknown" : `${count} available`,
    resetCreditsExpiresAt: "Expires (system local time)",
    resetCreditsExpand: (hiddenCount) => `Show ${hiddenCount} more`,
    resetCreditsCollapse: "Show less",
    planType: "Plan",
    recentSwitches: "Recent switches",
    switchRecordAction: "Switched to this account",
    noSwitchRecords: "No switch records yet",
    fromPrefix: "from",
    quickActions: "Quick actions",
    reauthorize: "Re-login",
    warmup: "Activate 5h window",
    warming: "Warming up",
    exportAccount: "Export account",
    exportAll: "Export all",
    deleteAccount: "Delete",
    switchAccount: "Switch",
    edit: "Edit",
    save: "Save",
    cancel: "Cancel",
    noMatchesTitle: "No matching accounts",
    noMatchesDescription: "Change the search or filters to view accounts.",
    emptyValue: "--",
    filterEnabled: "Enabled",
    filterDisabled: "Disabled",
    filterNormal: "Not degraded",
    filterDegraded: "Degraded",
    stateEnabled: "Enabled",
    stateDisabled: "Disabled",
    fingerprintNormal: "Normal",
    fingerprintDegraded: "Degraded",
    fingerprintFallback: "Fallback",
    fingerprintUncertain: "Uncertain",
    fingerprintUntested: "Probe",
    fingerprintSkipped: "Skipped",
    fingerprintProbing: "Probing...",
    fingerprintError: "Probe failed",
    fingerprintAction: "Probe fingerprint",
    fingerprintSectionTitle: "Model fingerprint",
    fingerprintTargetModel: "Target model",
    fingerprintDetectedModel: "Detected fingerprint",
    fingerprintConfidence: "Confidence",
    fingerprintTtft: "TTFT",
    fingerprintCheckedAt: "Checked at",
    fingerprintCheckedPrefix: "Checked",
    fingerprintEmpty: (models) =>
      `Not probed yet: ${models.map((m) => shortModelTag(m) || m).join(" / ")} (low)`,
    fingerprintConfigureModels: "Models",
    fingerprintProbeModelsLabel: "Probe models",
    fingerprintFallbackModelsLabel: "Fallback models (keep enabled)",
    fingerprintCustomModelPlaceholder: "Custom model ID",
    fingerprintAddModel: "Add",
    fingerprintResetDefault: "Reset",
    fingerprintClearModels: "Clear",
    fingerprintNotInBank: "No bank",
    fingerprintNextRecovery: "Next recovery probe",
    fingerprintAutoDisabledHint:
      "Degraded accounts are automatically disabled and skipped by auto-switch and the API proxy.",
    fingerprintSoftDegraded: "Low reasoning",
    fingerprintLongContextSoftDegraded: "Long-ctx dip",
    fingerprintEffortMismatch: "Heavy-tier dip",
    fingerprintModelMismatch: "Model mismatch",
    fingerprintAlertUntilPrefix: "Paused until",
    fingerprintClearAlertAction: "Clear deprioritization",
    enableToggleLabel: "ON",
  };
}

export function statusLabel(status: AccountStatus, text: UiCopy): string {
  if (status === "using") return text.statusUsing;
  if (status === "exhausted") return text.statusExhausted;
  if (status === "low") return text.statusLow;
  if (status === "issue") return text.statusIssue;
  return text.statusAvailable;
}

export type FingerprintBadgeTone =
  | "isNormal"
  | "isDegraded"
  | "isFallback"
  | "isUncertain"
  | "isError"
  | "isUntested";

export type FingerprintBadgeLine = {
  probeLabel: string;
  text: string;
  tone: FingerprintBadgeTone;
};

export type FingerprintBadgeView =
  | {
      kind: "single";
      tone: FingerprintBadgeTone;
      text: string;
      checkedAtText: string | null;
      buttonTone: FingerprintBadgeTone;
    }
  | {
      kind: "combined";
      tone: "isDegraded" | "isFallback";
      text: string;
      checkedAtText: string | null;
      buttonTone: "isDegraded" | "isFallback";
    }
  | {
      kind: "twoLine";
      lines: FingerprintBadgeLine[];
      checkedAtText: string | null;
      buttonTone: FingerprintBadgeTone;
    };

/** Collapses verbose backend model identifiers into short UI tags. */
export function shortModelTag(model: string | null | undefined): string {
  const trimmed = (model ?? "").trim();
  if (!trimmed) return "";
  const lower = trimmed.toLowerCase();
  if (lower === "gpt-6-astra/6.1-sol" || lower === "6-astra/6.1-sol") {
    return "6.1sol";
  }
  if (trimmed.includes("/")) {
    return trimmed
      .split("/")
      .map((part) => shortModelTag(part))
      .filter(Boolean)
      .join(" / ");
  }
  return trimmed
    .replace(/^gpt-/i, "")
    .replace(/^(\d+(?:\.\d+)?)-([a-z]+)/i, "$1$2");
}

function formatBadgeCheckedAt(
  fingerprint: AccountFingerprintSummary | null | undefined,
  text: UiCopy,
): string | null {
  const formatted = formatShortDateTime(fingerprint?.checkedAt);
  return formatted ? `${text.fingerprintCheckedPrefix} ${formatted}` : null;
}

function resolveProbeLine(
  probe: ModelFingerprintProbe | null | undefined,
  fallbackLabel: string,
  text: UiCopy,
): FingerprintBadgeLine & { detectedTag: string; degraded: boolean } {
  const label = shortModelTag(probe?.targetModel) || fallbackLabel;
  if (!probe) {
    return {
      probeLabel: label,
      text: `${label} ${text.fingerprintUntested}`,
      tone: "isUntested",
      detectedTag: "",
      degraded: false,
    };
  }
  if (probe.skipped) {
    return {
      probeLabel: label,
      text: `${label} ${text.fingerprintSkipped}`,
      tone: "isDegraded",
      detectedTag: "",
      degraded: false,
    };
  }
  const detectedTag = shortModelTag(
    probe.detectedModel || probe.detectedModelId,
  );
  if (detectedTag) {
    if (probe.degraded) {
      return {
        probeLabel: label,
        text: `${label}->${detectedTag}`,
        tone: probe.fallbackMatched ? "isFallback" : "isDegraded",
        detectedTag,
        degraded: true,
      };
    }
    if (probe.uncertain) {
      return {
        probeLabel: label,
        text: `${label}~${detectedTag}?`,
        tone: "isUncertain",
        detectedTag,
        degraded: false,
      };
    }
    return {
      probeLabel: label,
      text: `${label} ${text.fingerprintNormal}`,
      tone: "isNormal",
      detectedTag,
      degraded: false,
    };
  }
  if (probe.error) {
    return {
      probeLabel: label,
      text: `${label} ${text.fingerprintError}`,
      tone: "isError",
      detectedTag: "",
      degraded: false,
    };
  }
  return {
    probeLabel: label,
    text: `${label} ${text.fingerprintUntested}`,
    tone: "isUntested",
    detectedTag: "",
    degraded: false,
  };
}

export function isActiveSentinelAlert(
  alert: AccountSentinelAlert | null | undefined,
  nowSeconds = Math.floor(Date.now() / 1000),
): alert is AccountSentinelAlert {
  return Boolean(alert && alert.quarantinedUntil > nowSeconds);
}

function sentinelAlertBadgeLabel(
  alert: AccountSentinelAlert,
  text: UiCopy,
): string {
  switch (alert.kind) {
    case "long_context_soft_degraded":
      return text.fingerprintLongContextSoftDegraded;
    case "effort_mismatch":
      return text.fingerprintEffortMismatch;
    case "model_mismatch":
      return text.fingerprintModelMismatch;
    default:
      return text.fingerprintSoftDegraded;
  }
}

export function formatSentinelAlertDetail(
  alert: AccountSentinelAlert,
  text: UiCopy,
): string {
  const isZh = text.fingerprintNormal === "未降智";
  const locale = isZh ? "zh-CN" : "en-US";
  const untilText = formatFullDate(
    alert.quarantinedUntil,
    locale,
    text.emptyValue,
  );
  const modelTag = shortModelTag(alert.model) || alert.model;
  const effortSuffix = alert.effort ? ` (${alert.effort})` : "";
  const metrics =
    alert.baselineMedianTokens != null && alert.observedTokens != null
      ? isZh
        ? `思考中位数 ${alert.baselineMedianTokens} -> ${alert.observedTokens} tok`
        : `reasoning median ${alert.baselineMedianTokens} -> ${alert.observedTokens} tok`
      : alert.observedTokens != null
        ? isZh
          ? `观测思考 ${alert.observedTokens} tok`
          : `observed ${alert.observedTokens} tok`
        : null;
  const label = sentinelAlertBadgeLabel(alert, text);
  if (isZh) {
    const body = [
      `运行期被动哨兵（零探针）：${label} · ${modelTag}${effortSuffix}`,
      metrics,
      `已临时降权至 ${untilText}`,
    ]
      .filter(Boolean)
      .join("，");
    return body;
  }
  return [
    `Passive sentinel (zero probes): ${label} · ${modelTag}${effortSuffix}`,
    metrics,
    `deprioritized until ${untilText}`,
  ]
    .filter(Boolean)
    .join(", ");
}

/** Builds the single-line or stacked two-line badge representation with test time. */
export function resolveFingerprintBadgeView(
  fingerprint: AccountFingerprintSummary | null | undefined,
  text: UiCopy,
  sentinelAlert?: AccountSentinelAlert | null,
  nowSeconds = Math.floor(Date.now() / 1000),
): FingerprintBadgeView {
  const activeAlert = isActiveSentinelAlert(sentinelAlert, nowSeconds)
    ? sentinelAlert
    : null;
  const baseView = resolveStoredFingerprintBadgeView(fingerprint, text);
  if (activeAlert && baseView.buttonTone !== "isDegraded") {
    const untilText = formatShortDateTime(activeAlert.quarantinedUntil);
    return {
      kind: "single",
      tone: "isUncertain",
      text: sentinelAlertBadgeLabel(activeAlert, text),
      checkedAtText: untilText
        ? `${text.fingerprintAlertUntilPrefix} ${untilText}`
        : baseView.checkedAtText,
      buttonTone: "isUncertain",
    };
  }
  return baseView;
}

function resolveStoredFingerprintBadgeView(
  fingerprint: AccountFingerprintSummary | null | undefined,
  text: UiCopy,
): FingerprintBadgeView {
  if (!fingerprint) {
    return {
      kind: "single",
      tone: "isUntested",
      text: text.fingerprintUntested,
      checkedAtText: null,
      buttonTone: "isUntested",
    };
  }

  const checkedAtText = formatBadgeCheckedAt(fingerprint, text);
  const probes = resolveSummaryProbes(fingerprint);
  if (probes.length === 1) {
    const line = resolveProbeLine(probes[0], probes[0].targetModel, text);
    return {
      kind: "single",
      tone: line.tone,
      text: line.text,
      checkedAtText,
      buttonTone: line.tone,
    };
  }
  if (probes.length >= 2) {
    const resolvedLines = probes.map((probe) =>
      resolveProbeLine(probe, probe.targetModel, text),
    );
    const firstTag = resolvedLines[0].detectedTag;
    const firstTone = resolvedLines[0].tone;
    if (
      firstTag &&
      (firstTone === "isDegraded" || firstTone === "isFallback") &&
      resolvedLines.every(
        (line) =>
          line.degraded &&
          line.tone === firstTone &&
          line.detectedTag &&
          line.detectedTag.toLowerCase() === firstTag.toLowerCase(),
      )
    ) {
      return {
        kind: "combined",
        tone: firstTone,
        text: `${resolvedLines.map((line) => line.probeLabel).join("、")}->${firstTag}`,
        checkedAtText,
        buttonTone: firstTone,
      };
    }
    const buttonTone: FingerprintBadgeTone = resolvedLines.every(
      (line) => line.tone === "isNormal",
    )
      ? "isNormal"
      : resolvedLines.some((line) => line.tone === "isDegraded")
        ? "isDegraded"
        : resolvedLines.some((line) => line.tone === "isError")
          ? "isError"
          : resolvedLines.some((line) => line.tone === "isFallback")
            ? "isFallback"
            : resolvedLines.some((line) => line.tone === "isUncertain")
              ? "isUncertain"
              : "isUntested";
    return {
      kind: "twoLine",
      lines: resolvedLines.map(({ probeLabel, text: lineText, tone }) => ({
        probeLabel,
        text: lineText,
        tone,
      })),
      checkedAtText,
      buttonTone,
    };
  }

  const legacyTag = shortModelTag(
    fingerprint.detectedModel || fingerprint.detectedModelId,
  );
  if (legacyTag) {
    if (fingerprint.degraded) {
      const targetTag = shortModelTag(fingerprint.targetModel) || "6.1sol";
      const tone = fingerprint.fallbackMatched ? "isFallback" : "isDegraded";
      return {
        kind: "single",
        tone,
        text: `${targetTag}->${legacyTag}`,
        checkedAtText,
        buttonTone: tone,
      };
    }
    if (fingerprint.uncertain) {
      const targetTag = shortModelTag(fingerprint.targetModel) || "6.1sol";
      return {
        kind: "single",
        tone: "isUncertain",
        text: `${targetTag}~${legacyTag}?`,
        checkedAtText,
        buttonTone: "isUncertain",
      };
    }
    return {
      kind: "single",
      tone: "isNormal",
      text: `${text.fingerprintNormal} · ${legacyTag}`,
      checkedAtText,
      buttonTone: "isNormal",
    };
  }

  if (fingerprint.error) {
    return {
      kind: "single",
      tone: "isError",
      text: text.fingerprintError,
      checkedAtText,
      buttonTone: "isError",
    };
  }

  return {
    kind: "single",
    tone: "isUntested",
    text: text.fingerprintUntested,
    checkedAtText: null,
    buttonTone: "isUntested",
  };
}

function formatConfidence(confidence: number | null | undefined): string | null {
  return confidence !== null && confidence !== undefined
    ? `${(confidence * 100).toFixed(2)}%`
    : null;
}

/** Formats tooltip text for a single model probe or an account's dual-model summary. */
export function formatFingerprintTooltip(
  fingerprint: AccountFingerprintSummary | null | undefined,
  text: UiCopy,
  sentinelAlert?: AccountSentinelAlert | null,
  nowSeconds = Math.floor(Date.now() / 1000),
): string {
  const alertLine = isActiveSentinelAlert(sentinelAlert, nowSeconds)
    ? formatSentinelAlertDetail(sentinelAlert, text)
    : null;
  const baseTooltip = formatStoredFingerprintTooltip(fingerprint, text);
  return alertLine ? `${alertLine}\n${baseTooltip}` : baseTooltip;
}

function formatStoredFingerprintTooltip(
  fingerprint: AccountFingerprintSummary | null | undefined,
  text: UiCopy,
): string {
  if (!fingerprint) return text.fingerprintAction;
  const locale = text.fingerprintNormal === "未降智" ? "zh-CN" : "en-US";
  const checkedLine =
    fingerprint.checkedAt > 0
      ? `${text.fingerprintCheckedAt}: ${formatFullDate(fingerprint.checkedAt, locale, text.emptyValue)}`
      : null;
  const nextRecoveryLine =
    fingerprint.autoDisabledByFingerprint && fingerprint.nextRecoveryAt != null
      ? `${text.fingerprintNextRecovery}: ${formatFullDate(fingerprint.nextRecoveryAt, locale, text.emptyValue)}`
      : null;
  const probes = resolveSummaryProbes(fingerprint);
  if (probes.length > 0) {
    const lines = probes.map((probe) => {
      const label = `${shortModelTag(probe.targetModel) || probe.targetModel} (${probe.effort})`;
      if (probe.skipped) {
        return `${label}: ${text.fingerprintSkipped}`;
      }
      const detected = probe.detectedModel || probe.detectedModelId;
      const confidence = formatConfidence(probe.confidence);
      if (detected) {
        const statusText = probe.degraded
          ? probe.fallbackMatched
            ? `${text.fingerprintFallback} -> ${shortModelTag(detected)}`
            : `${text.fingerprintDegraded} -> ${shortModelTag(detected)}`
          : probe.uncertain
            ? `${text.fingerprintUncertain} (~${shortModelTag(detected)})`
            : `${text.fingerprintNormal} -> ${shortModelTag(detected)}`;
        return `${label}: ${statusText}${confidence ? ` (${confidence})` : ""}${probe.error ? ` [${probe.error}]` : ""}`;
      }
      return `${label}: ${probe.error || text.fingerprintUntested}`;
    });
    if (checkedLine) {
      lines.push(checkedLine);
    }
    if (nextRecoveryLine) {
      lines.push(nextRecoveryLine);
    }
    if (
      fingerprint.error &&
      !probes.some((item) => item.error === fingerprint.error)
    ) {
      lines.push(fingerprint.error);
    }
    return lines.join("\n");
  }
  const detected = fingerprint.detectedModel || fingerprint.detectedModelId;
  const confidence = formatConfidence(fingerprint.confidence);
  if (detected) {
    const base = `${fingerprint.targetModel} -> ${detected}${confidence ? ` (${confidence})` : ""}`;
    return [
      base,
      checkedLine,
      nextRecoveryLine,
      fingerprint.error ? `(${fingerprint.error})` : null,
    ]
      .filter(Boolean)
      .join("\n");
  }
  return [fingerprint.error || text.fingerprintAction, checkedLine, nextRecoveryLine]
    .filter(Boolean)
    .join("\n");
}
