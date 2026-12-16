import { useMemo, useState } from "react";
import type { FingerprintProbeModelOption } from "../../types/app";
import {
  DEFAULT_FINGERPRINT_PROBE_MODELS,
  FALLBACK_FINGERPRINT_PROBE_MODEL_OPTIONS,
  getUiCopy,
} from "../accounts/accountCopy";

type Props = {
  selectedModels: string[];
  options?: readonly FingerprintProbeModelOption[];
  disabled?: boolean;
  locale: string;
  compact?: boolean;
  allowEmpty?: boolean;
  onChange: (models: string[]) => void;
};

function isDefaultSelection(models: string[]): boolean {
  return (
    models.length === DEFAULT_FINGERPRINT_PROBE_MODELS.length &&
    models.every(
      (model, index) => model === DEFAULT_FINGERPRINT_PROBE_MODELS[index],
    )
  );
}

export function FingerprintModelPicker({
  selectedModels,
  options,
  disabled = false,
  locale,
  compact = false,
  allowEmpty = false,
  onChange,
}: Props) {
  const text = getUiCopy(locale);
  const [customInput, setCustomInput] = useState("");
  const activeModels = useMemo(
    () =>
      allowEmpty || selectedModels.length > 0
        ? selectedModels
        : [...DEFAULT_FINGERPRINT_PROBE_MODELS],
    [allowEmpty, selectedModels],
  );
  const selectedSet = useMemo(() => new Set(activeModels), [activeModels]);

  const choices = useMemo(() => {
    const base =
      options && options.length > 0
        ? options
        : FALLBACK_FINGERPRINT_PROBE_MODEL_OPTIONS;
    const seen = new Set<string>();
    const list: FingerprintProbeModelOption[] = [];
    for (const item of base) {
      const id = item.id.trim().toLowerCase();
      if (!id || seen.has(id)) continue;
      seen.add(id);
      list.push({ ...item, id });
    }
    for (const selected of activeModels) {
      const id = selected.trim().toLowerCase();
      if (!id || seen.has(id)) continue;
      seen.add(id);
      list.push({ id, displayName: id, inDetectorBank: false });
    }
    return list;
  }, [activeModels, options]);

  const toggleModel = (modelId: string, checked: boolean) => {
    if (checked) {
      if (selectedSet.has(modelId)) return;
      onChange([...activeModels, modelId]);
      return;
    }
    if (!allowEmpty && activeModels.length <= 1) return;
    onChange(activeModels.filter((item) => item !== modelId));
  };

  const addCustomModel = () => {
    const normalized = customInput.trim().toLowerCase();
    if (!normalized) return;
    setCustomInput("");
    if (selectedSet.has(normalized)) return;
    onChange([...activeModels, normalized]);
  };

  return (
    <div
      className={`fingerprintModelPicker${compact ? " isCompact" : ""}`}
    >
      <div className="warmupAccountChoices fingerprintModelChoices">
        {choices.map((option) => {
          const checked = selectedSet.has(option.id);
          return (
            <label key={option.id} className="warmupAccountChoice">
              <input
                type="checkbox"
                checked={checked}
                disabled={
                  disabled || (!allowEmpty && checked && activeModels.length <= 1)
                }
                onChange={(event) =>
                  toggleModel(option.id, event.currentTarget.checked)
                }
              />
              <span>{option.id}</span>
              {!option.inDetectorBank && (
                <span className="fingerprintModelBankTag">
                  {text.fingerprintNotInBank}
                </span>
              )}
            </label>
          );
        })}
      </div>
      <div className="fingerprintModelCustomRow">
        <input
          type="text"
          className="fingerprintModelInput"
          value={customInput}
          disabled={disabled}
          placeholder={text.fingerprintCustomModelPlaceholder}
          onChange={(event) => setCustomInput(event.currentTarget.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              addCustomModel();
            }
          }}
        />
        <button
          type="button"
          className="ghost fingerprintModelActionButton"
          disabled={disabled || !customInput.trim()}
          onClick={addCustomModel}
        >
          {text.fingerprintAddModel}
        </button>
        {allowEmpty ? (
          activeModels.length > 0 && (
            <button
              type="button"
              className="ghost fingerprintModelActionButton"
              disabled={disabled}
              onClick={() => onChange([])}
            >
              {text.fingerprintClearModels}
            </button>
          )
        ) : (
          !isDefaultSelection(activeModels) && (
            <button
              type="button"
              className="ghost fingerprintModelActionButton"
              disabled={disabled}
              onClick={() => onChange([...DEFAULT_FINGERPRINT_PROBE_MODELS])}
            >
              {text.fingerprintResetDefault}
            </button>
          )
        )}
      </div>
    </div>
  );
}
