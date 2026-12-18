import { PageFrame } from "../ui/PageFrame";
import type { CodexController } from "../../types/workspace";
import type { AccountsGridProps } from "../accounts/types";
import { ClassicAccountsGrid } from "../classic/ClassicAccountsGrid";
import { ClassicMetaStrip } from "../classic/ClassicMetaStrip";
import { ClassicAccountActions } from "../classic/ClassicAccountActions";
import { moveAccountGroup } from "../../utils/accountDisplayOrder";

export function AccountsView({
  c,
}: {
  c: CodexController;
}) {
  const actions: AccountsGridProps = {
    accountOrder: c.settings.accountOrder,
    orderingAccounts: c.savingSettings,
    onMoveAccount: (account, direction) => void c.updateSettings({
      accountOrder: moveAccountGroup(c.accounts, c.settings.accountOrder, account.accountKey, direction),
    }),
    onSmartSwitch: () => void c.onSmartSwitch(),
    smartSwitching: c.smartSwitching,
    accounts: c.accounts,
    loading: c.loading,
    usageRefreshing: c.usageRefreshInFlight,
    showInitialUsageRefresh: c.initialUsageRefreshPending,
    usageRefreshError: c.usageRefreshError,
    exportingAccounts: c.exportingAccounts,
    authBusy: c.authBusy,
    switchingId: c.switchingId,
    warmingAccountId: c.warmingAccountId,
    resettingAccountId: c.resettingAccountId,
    onUseResetCredit: c.onUseResetCredit,
    renamingAccountId: c.renamingAccountId,
    pendingDeleteId: c.pendingDeleteId,
    onExportAll: () => void c.onExportAccounts(),
    onExport: (account) => void c.onExportAccounts(account),
    onReauthorize: (account) => void c.onReauthorizeAccount(account),
    onEditApiAccount: c.apiAccountEditor.open,
    onWarmup: c.onWarmupAccount,
    onRename: c.onRenameAccountLabel,
    onToggleApiProxy: c.onToggleAccountApiProxy,
    onSwitch: c.onSwitch,
    onDelete: (account) => void c.onDelete(account),
    accountFingerprints: c.settings.accountFingerprints,
    accountSentinelAlerts: c.accountSentinelAlerts,
    onClearAccountSentinelAlert: c.onClearAccountSentinelAlert,
    fingerprintProbeModels: c.settings.fingerprintProbeModels,
    fingerprintFallbackModels: c.settings.fingerprintFallbackModels,
    fingerprintProbeModelOptions: c.fingerprintProbeModelOptions,
    savingFingerprintModels: c.savingSettings,
    onUpdateFingerprintProbeModels: (models) =>
      void c.updateSettings(
        { fingerprintProbeModels: models },
        { keepInteractive: true },
      ),
    onUpdateFingerprintFallbackModels: (models) =>
      void c.updateSettings(
        { fingerprintFallbackModels: models },
        { keepInteractive: true },
      ),
    probingAccountKeys: c.probingAccountKeys,
    probingAllFingerprints: c.probingAllFingerprints,
    onProbeFingerprints: c.onProbeAccountFingerprints,
  };
  return (
    <PageFrame kind="list" className="accountsPage">
      <ClassicAccountsGrid
        {...actions}
        tokenUsage={c.tokenUsage}
        tokenUsageError={c.tokenUsageError}
        leadingContent={
          <ClassicMetaStrip
            accounts={c.accounts}
            exportingAccounts={c.exportingAccounts}
            onExportAccounts={actions.onExportAll}
            autoSwitchStatus={c.autoSwitchStatus}
            autoSwitchOnExhaustion={c.settings.autoSwitchOnExhaustion}
            codexProxyBound={c.codexProxyMode}
            savingSettings={c.savingSettings}
            onToggleAutoSwitch={(checked) =>
              void c.updateSettings(
                { autoSwitchOnExhaustion: checked },
                { keepInteractive: true },
              )
            }
          />
        }
        toolbarActions={
          <ClassicAccountActions
            onOpenAddDialog={c.onOpenAddDialog}
            onSmartSwitch={actions.onSmartSwitch}
            onLaunchCodexApp={() => void c.onLaunchCodexApp()}
            onProbeAllFingerprints={() => void c.onProbeAccountFingerprints()}
            fingerprintProbeModels={c.settings.fingerprintProbeModels}
            probingAllFingerprints={c.probingAllFingerprints}
            smartSwitching={c.smartSwitching || c.authBusy}
            launchingCodexApp={c.launchingCodexApp}
          />
        }
      />
    </PageFrame>
  );
}
