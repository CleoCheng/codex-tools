import { useState } from "react";
import { uiCopy } from "../../i18n/uiCopy";
import { ClassicQuickActions } from "./ClassicQuickActions";
import { ClassicAccountDetailHeader } from "./ClassicAccountDetailHeader";
import { ClassicRecentSwitches } from "./ClassicRecentSwitches";
import { MembershipExpiry } from "../accounts/MembershipExpiry";
import { UsageFreshnessBadge } from "../accounts/UsageFreshnessBadge";
import { AccountOrderControls } from "../accounts/AccountOrderControls";
import { ResetCreditsSection } from "../accounts/ResetCreditsSection";
import { UsageMeter } from "./ClassicUsageMeter";
import { ClassicAccountTokenCard } from "./ClassicAccountTokenCard";
import type { ClassicAccountsWorkspace } from "./useClassicAccounts";
import {
  DEFAULT_FINGERPRINT_PROBE_MODELS,
  formatSentinelAlertDetail,
  isActiveSentinelAlert,
  resolveFingerprintBadgeView,
  resolveSummaryProbes,
  shortModelTag,
} from "../accounts/accountCopy";
import { FingerprintBadge } from "../accounts/FingerprintBadge";
import { FingerprintModelPicker } from "../settings/FingerprintModelPicker";
export function ClassicAccountDetail({
  workspace,
}: {
  workspace: ClassicAccountsWorkspace;
}) {
  const {
    copy,
    locale,
    text,
    selectedRow,
    switchRecords,
    expandedResetCreditsByAccount,
    toggleResetCredits,
    usageRefreshing,
    showInitialUsageRefresh,
    usageRefreshError,
    authBusy,
    onReauthorize,
    tokenUsageByAccount,
    actions,
  } = workspace;

  const [configuringFingerprintModels, setConfiguringFingerprintModels] =
    useState(false);

  const configuredProbeModels =
    actions.fingerprintProbeModels && actions.fingerprintProbeModels.length > 0
      ? actions.fingerprintProbeModels
      : [...DEFAULT_FINGERPRINT_PROBE_MODELS];
  const configuredFallbackModels = actions.fingerprintFallbackModels ?? [];

  const selectedFingerprint = selectedRow
    ? actions.accountFingerprints?.[selectedRow.account.accountKey]
    : undefined;
  const selectedSentinelAlertRaw = selectedRow
    ? actions.accountSentinelAlerts?.[selectedRow.account.accountKey]
    : undefined;
  const selectedSentinelAlert = isActiveSentinelAlert(selectedSentinelAlertRaw)
    ? selectedSentinelAlertRaw
    : null;
  const selectedProbingFingerprint = selectedRow
    ? Boolean(
        actions.probingAccountKeys?.includes(selectedRow.account.accountKey),
      )
    : false;

  return (
    <aside className="accountDetailPanel" aria-label={text.detailsTitle}>
      {selectedRow ? (
        <>
          <ClassicAccountDetailHeader workspace={workspace} />

          <section className="detailCard">
            <div className="detailCardTitle">
              <h3>{text.usageOverview}</h3>
              <UsageFreshnessBadge
                account={selectedRow.account}
                refreshing={usageRefreshing}
                showInitialRefresh={showInitialUsageRefresh}
                refreshError={usageRefreshError}
                locale={locale}
                copy={copy.accountsGrid}
              />
            </div>
            <UsageMeter
              label={text.fiveHourUsage}
              windowLabel="5h"
              window={selectedRow.account.usage?.fiveHour ?? null}
              text={text}
              locale={locale}
            />
            <UsageMeter
              label={text.weekUsage}
              windowLabel="1w"
              window={selectedRow.account.usage?.oneWeek ?? null}
              text={text}
              locale={locale}
            />
          </section>

          {selectedRow.account.sourceKind !== "relay" && (
            <section className="detailCard fingerprintDetailCard">
              <div className="detailCardTitle">
                <h3>{text.fingerprintSectionTitle}</h3>
                {(selectedProbingFingerprint ||
                  selectedFingerprint ||
                  selectedSentinelAlert) && (
                  <FingerprintBadge
                    view={resolveFingerprintBadgeView(
                      selectedFingerprint,
                      text,
                      selectedSentinelAlert,
                    )}
                    probing={selectedProbingFingerprint}
                    probingLabel={text.fingerprintProbing}
                  />
                )}
              </div>

              {selectedSentinelAlert && (
                <p className="fingerprintDetailNote isUncertain">
                  {formatSentinelAlertDetail(selectedSentinelAlert, text)}
                </p>
              )}

              {selectedFingerprint ? (
                <>
                  <dl className="detailFingerprintGrid">
                    <div>
                      <dt>{text.fingerprintTargetModel}</dt>
                      <dd>
                        {shortModelTag(selectedFingerprint.targetModel) ||
                          selectedFingerprint.targetModel}
                      </dd>
                    </div>
                    <div>
                      <dt>{text.fingerprintDetectedModel}</dt>
                      <dd
                        className={`detailFingerprintValue ${
                          selectedFingerprint.detectedModel ||
                          selectedFingerprint.detectedModelId
                            ? selectedFingerprint.degraded
                              ? selectedFingerprint.fallbackMatched
                                ? "isFallback"
                                : "isDegraded"
                              : selectedFingerprint.uncertain
                                ? "isUncertain"
                                : "isNormal"
                            : selectedFingerprint.error
                              ? "isError"
                              : ""
                        }`}
                      >
                        {shortModelTag(
                          selectedFingerprint.detectedModel ||
                            selectedFingerprint.detectedModelId,
                        ) ||
                          (selectedFingerprint.error
                            ? text.fingerprintError
                            : text.emptyValue)}
                      </dd>
                    </div>
                    {resolveSummaryProbes(selectedFingerprint).map((probe) => {
                        const probeName = `${shortModelTag(probe.targetModel) || probe.targetModel} (${probe.effort})`;
                        const probeDetected = shortModelTag(
                          probe.detectedModel || probe.detectedModelId,
                        );
                        const probeTone = probe.skipped
                          ? "isDegraded"
                          : probeDetected
                            ? probe.degraded
                              ? probe.fallbackMatched
                                ? "isFallback"
                                : "isDegraded"
                              : probe.uncertain
                                ? "isUncertain"
                                : "isNormal"
                            : probe.error
                              ? "isError"
                              : "";
                        const parts: string[] = [];
                        if (probe.skipped) {
                          parts.push(text.fingerprintSkipped);
                        } else if (probeDetected) {
                          if (probe.degraded) {
                            parts.push(
                              probe.fallbackMatched
                                ? `-> ${probeDetected} (${text.fingerprintFallback})`
                                : `-> ${probeDetected}`,
                            );
                          } else if (probe.uncertain) {
                            parts.push(
                              `~${probeDetected} (${text.fingerprintUncertain})`,
                            );
                          } else {
                            parts.push(
                              `${text.fingerprintNormal} · ${probeDetected}`,
                            );
                          }
                        } else if (probe.error) {
                          parts.push(probe.error);
                        } else {
                          parts.push(text.emptyValue);
                        }
                        if (probe.hardMismatch) {
                          parts.push(
                            locale === "zh-CN"
                              ? "模型名失配"
                              : "model mismatch",
                          );
                        }
                        if (probe.mixedRouting) {
                          parts.push(
                            locale === "zh-CN"
                              ? "混合路由"
                              : "mixed routing",
                          );
                        }
                        if (
                          probe.confidence !== null &&
                          probe.confidence !== undefined
                        ) {
                          parts.push(`${(probe.confidence * 100).toFixed(1)}%`);
                        } else if (
                          probe.margin !== null &&
                          probe.margin !== undefined
                        ) {
                          const sign = probe.margin >= 0 ? "+" : "";
                          parts.push(`Δ${sign}${probe.margin.toFixed(2)}`);
                        }
                        if (
                          probe.ttftMs !== null &&
                          probe.ttftMs !== undefined
                        ) {
                          parts.push(`${probe.ttftMs}ms`);
                        }
                        const probeTitle =
                          probe.error ||
                          (probe.upstreamResponseModel
                            ? `response.model: ${probe.upstreamResponseModel}`
                            : undefined);
                        return (
                          <div key={probe.targetModel}>
                            <dt>{probeName}</dt>
                            <dd
                              className={`detailFingerprintValue ${probeTone}`}
                              title={probeTitle}
                            >
                              {parts.join(" · ")}
                            </dd>
                          </div>
                        );
                      })}
                    <div>
                      <dt>{text.fingerprintConfidence}</dt>
                      <dd>
                        {selectedFingerprint.confidence !== null &&
                        selectedFingerprint.confidence !== undefined
                          ? `${(selectedFingerprint.confidence * 100).toFixed(2)}%${
                              selectedFingerprint.score !== null &&
                              selectedFingerprint.score !== undefined
                                ? ` (${selectedFingerprint.score.toFixed(2)})`
                                : ""
                            }`
                          : selectedFingerprint.score !== null &&
                              selectedFingerprint.score !== undefined
                            ? selectedFingerprint.score.toFixed(2)
                            : text.emptyValue}
                      </dd>
                    </div>
                    <div>
                      <dt>{text.fingerprintTtft}</dt>
                      <dd>
                        {selectedFingerprint.ttftMs !== null &&
                        selectedFingerprint.ttftMs !== undefined
                          ? `${(selectedFingerprint.ttftMs / 1000).toFixed(2)}s`
                          : text.emptyValue}
                      </dd>
                    </div>
                    <div>
                      <dt>{text.fingerprintCheckedAt}</dt>
                      <dd>
                        {new Date(
                          selectedFingerprint.checkedAt * 1000,
                        ).toLocaleString(locale === "zh-CN" ? "zh-CN" : "en-US")}
                      </dd>
                    </div>
                    {selectedFingerprint.autoDisabledByFingerprint &&
                      !selectedRow.account.apiProxyEnabled &&
                      selectedFingerprint.nextRecoveryAt != null && (
                        <div>
                          <dt>{text.fingerprintNextRecovery}</dt>
                          <dd>
                            {new Date(
                              selectedFingerprint.nextRecoveryAt * 1000,
                            ).toLocaleString(
                              locale === "zh-CN" ? "zh-CN" : "en-US",
                            )}
                          </dd>
                        </div>
                      )}
                  </dl>
                  {selectedFingerprint.error && (
                    <p className="fingerprintDetailNote isError">
                      {selectedFingerprint.error}
                    </p>
                  )}
                  {selectedFingerprint.degraded &&
                    !selectedFingerprint.fallbackMatched &&
                    !selectedRow.account.apiProxyEnabled && (
                      <p className="fingerprintDetailNote isDegraded">
                        {text.fingerprintAutoDisabledHint}
                      </p>
                    )}
                </>
              ) : (
                <p className="fingerprintDetailNote">
                  {text.fingerprintEmpty(configuredProbeModels)}
                </p>
              )}

              <div className="fingerprintDetailActions">
                {selectedSentinelAlert &&
                  actions.onClearAccountSentinelAlert && (
                    <button
                      type="button"
                      className="ghost fingerprintDetailProbeButton"
                      disabled={authBusy}
                      onClick={() =>
                        void actions.onClearAccountSentinelAlert?.(
                          selectedRow.account.accountKey,
                        )
                      }
                    >
                      {text.fingerprintClearAlertAction}
                    </button>
                  )}
                <button
                  type="button"
                  className="ghost fingerprintDetailProbeButton"
                  disabled={
                    selectedProbingFingerprint ||
                    Boolean(actions.probingAllFingerprints) ||
                    authBusy
                  }
                  onClick={() =>
                    void actions.onProbeFingerprints?.([selectedRow.account])
                  }
                >
                  {selectedProbingFingerprint
                    ? text.fingerprintProbing
                    : text.fingerprintAction}
                </button>
                {(actions.onUpdateFingerprintProbeModels ||
                  actions.onUpdateFingerprintFallbackModels) && (
                  <button
                    type="button"
                    className={`ghost fingerprintDetailProbeButton${configuringFingerprintModels ? " isActive" : ""}`}
                    aria-expanded={configuringFingerprintModels}
                    onClick={() =>
                      setConfiguringFingerprintModels((value) => !value)
                    }
                  >
                    {text.fingerprintConfigureModels}
                  </button>
                )}
              </div>

              {configuringFingerprintModels &&
                (actions.onUpdateFingerprintProbeModels ||
                  actions.onUpdateFingerprintFallbackModels) && (
                  <div className="fingerprintModelConfigStack">
                    {actions.onUpdateFingerprintProbeModels && (
                      <div className="fingerprintModelConfigGroup">
                        <span className="fingerprintModelConfigLabel">
                          {text.fingerprintProbeModelsLabel}
                        </span>
                        <FingerprintModelPicker
                          compact
                          selectedModels={configuredProbeModels}
                          options={actions.fingerprintProbeModelOptions}
                          disabled={Boolean(actions.savingFingerprintModels)}
                          locale={locale}
                          onChange={actions.onUpdateFingerprintProbeModels}
                        />
                      </div>
                    )}
                    {actions.onUpdateFingerprintFallbackModels && (
                      <div className="fingerprintModelConfigGroup">
                        <span className="fingerprintModelConfigLabel">
                          {text.fingerprintFallbackModelsLabel}
                        </span>
                        <FingerprintModelPicker
                          compact
                          allowEmpty
                          selectedModels={configuredFallbackModels}
                          options={actions.fingerprintProbeModelOptions}
                          disabled={Boolean(actions.savingFingerprintModels)}
                          locale={locale}
                          onChange={actions.onUpdateFingerprintFallbackModels}
                        />
                      </div>
                    )}
                  </div>
                )}
            </section>
          )}

          <ClassicAccountTokenCard
            account={selectedRow.account}
            usage={tokenUsageByAccount.get(selectedRow.account.accountId)}
            locale={locale}
            emptyValue={text.emptyValue}
          />

          <details className="inspectorSecondary"><summary>{uiCopy(locale).accountManagement}</summary>
          <section className="detailMetaGrid">
            <MembershipExpiry
              account={selectedRow.account}
              locale={locale}
              authBusy={authBusy}
              reauthorizeLabel={text.reauthorize}
              onReauthorize={onReauthorize}
            />
          </section>

          <AccountOrderControls account={selectedRow.account} actions={workspace.actions} />
          <ResetCreditsSection
            key={selectedRow.account.id}
            busy={workspace.actions.authBusy}
            onUseCredit={workspace.actions.onUseResetCredit}
            account={selectedRow.account}
            expanded={Boolean(
              expandedResetCreditsByAccount[selectedRow.account.id],
            )}
            locale={locale}
            text={text}
            onToggle={() => toggleResetCredits(selectedRow.account.id)}
          />

          <ClassicRecentSwitches
            records={switchRecords}
            locale={locale}
            text={text}
          />

          </details>
          <ClassicQuickActions workspace={workspace} />
        </>
      ) : (
        <div className="detailEmpty">
          <h3>{copy.accountsGrid.emptyTitle}</h3>
          <p>{copy.accountsGrid.emptyDescription}</p>
        </div>
      )}
    </aside>
  );
}
