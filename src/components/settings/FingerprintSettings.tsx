import { SwitchField } from "../SwitchField";
import { FingerprintModelPicker } from "./FingerprintModelPicker";
import type { SettingsWorkspace } from "./useSettingsWorkspace";

function formatBankSource(source: string, isZh: boolean): string {
  switch (source) {
    case "remote":
      return isZh ? "在线热更新" : "Live updated";
    case "cached":
      return isZh ? "本地热更新缓存" : "Cached hot-update";
    default:
      return isZh ? "内置" : "Built-in";
  }
}

function formatBankBuiltAt(builtAt: string | null | undefined, locale: string): string | null {
  if (!builtAt) return null;
  const parsed = new Date(builtAt);
  if (Number.isNaN(parsed.getTime())) {
    return builtAt;
  }
  return parsed.toLocaleString(locale === "zh-CN" ? "zh-CN" : "en-US", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function FingerprintSettings({
  workspace,
}: {
  workspace: SettingsWorkspace;
}) {
  const {
    settings,
    savingSettings,
    onUpdateSettings,
    fingerprintProbeModelOptions,
    fingerprintBankStatus,
    refreshingFingerprintBank,
    onRefreshFingerprintBank,
    copy,
    locale,
  } = workspace;
  const isZh = locale === "zh-CN";
  const builtAtText = formatBankBuiltAt(fingerprintBankStatus?.builtAt, locale);
  const bankSummary = fingerprintBankStatus
    ? [
        builtAtText,
        isZh
          ? `${fingerprintBankStatus.modelCount} 模型 (GPT ${fingerprintBankStatus.gptModelCount})`
          : `${fingerprintBankStatus.modelCount} models (${fingerprintBankStatus.gptModelCount} GPT)`,
        formatBankSource(fingerprintBankStatus.source, isZh),
      ]
        .filter(Boolean)
        .join(" · ")
    : null;

  return (
    <div className="settingsGroup">
      <div className="settingRow settingRowCompact warmupSettingsRow">
        <div className="settingMeta">
          <strong>{copy.settings.fingerprint.modelsLabel}</strong>
        </div>
        <FingerprintModelPicker
          selectedModels={settings.fingerprintProbeModels}
          options={fingerprintProbeModelOptions}
          disabled={savingSettings}
          locale={locale}
          onChange={(models) =>
            onUpdateSettings({ fingerprintProbeModels: models })
          }
        />
      </div>
      <div className="settingRow settingRowCompact warmupSettingsRow">
        <div className="settingMeta">
          <strong>{copy.settings.fingerprint.fallbackModelsLabel}</strong>
        </div>
        <FingerprintModelPicker
          allowEmpty
          selectedModels={settings.fingerprintFallbackModels}
          options={fingerprintProbeModelOptions}
          disabled={savingSettings}
          locale={locale}
          onChange={(models) =>
            onUpdateSettings({ fingerprintFallbackModels: models })
          }
        />
      </div>
      <SwitchField
        checked={settings.fingerprintAutoRecoveryEnabled}
        onChange={(checked) =>
          onUpdateSettings({ fingerprintAutoRecoveryEnabled: checked })
        }
        label={copy.settings.fingerprint.autoRecoveryLabel}
        description={copy.settings.fingerprint.autoRecoveryDescription}
        checkedText={copy.settings.fingerprint.autoRecoveryCheckedText}
        uncheckedText={copy.settings.fingerprint.autoRecoveryUncheckedText}
        disabled={savingSettings}
      />
      <SwitchField
        checked={settings.fingerprintConservativePacing}
        onChange={(checked) =>
          onUpdateSettings({ fingerprintConservativePacing: checked })
        }
        label={copy.settings.fingerprint.conservativePacingLabel}
        description={copy.settings.fingerprint.conservativePacingDescription}
        checkedText={copy.settings.fingerprint.conservativePacingCheckedText}
        uncheckedText={copy.settings.fingerprint.conservativePacingUncheckedText}
        disabled={savingSettings}
      />
      <div className="settingRow">
        <div className="settingMeta">
          <strong>{copy.settings.fingerprint.bankLabel}</strong>
          <span className="settingDescription">
            {copy.settings.fingerprint.bankDescription}
          </span>
          {bankSummary && (
            <span className="settingDescription fingerprintBankMeta">
              {bankSummary}
            </span>
          )}
          {fingerprintBankStatus?.lastError && (
            <span className="settingDescription isError">
              {fingerprintBankStatus.lastError}
            </span>
          )}
        </div>
        <div className="settingActionGroup">
          <button
            type="button"
            className="ghost fingerprintModelActionButton"
            onClick={() => onRefreshFingerprintBank?.()}
            disabled={refreshingFingerprintBank || !onRefreshFingerprintBank}
          >
            {refreshingFingerprintBank
              ? copy.settings.fingerprint.bankRefreshing
              : copy.settings.fingerprint.bankRefreshAction}
          </button>
        </div>
      </div>
    </div>
  );
}
