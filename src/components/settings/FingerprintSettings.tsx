import { FingerprintModelPicker } from "./FingerprintModelPicker";
import type { SettingsWorkspace } from "./useSettingsWorkspace";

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
    copy,
    locale,
  } = workspace;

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
    </div>
  );
}
