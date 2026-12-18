import type {
  AccountFingerprintSummary,
  AccountSentinelAlert,
  AccountSummary,
  FingerprintProbeModelOption,
} from "../../types/app";

export type AccountGroup = {
  id: string;
  variants: AccountSummary[];
};

export type AccountRow = AccountGroup & {
  account: AccountSummary;
};

export type SwitchRecord = {
  id: string;
  target: string;
  source: string;
  timestamp: number;
};

export type AccountStatus =
  | "using"
  | "available"
  | "low"
  | "exhausted"
  | "issue";
export type StatusFilter =
  | AccountStatus
  | "all"
  | "normal"
  | "degraded"
  | "enabled"
  | "disabled";

export type UiCopy = {
  searchPlaceholder: string;
  allStatuses: string;
  allPlans: string;
  proxyEnabled: string;
  statusUsing: string;
  statusAvailable: string;
  statusLow: string;
  statusExhausted: string;
  statusIssue: string;
  issueFallbackReason: string;
  tokenUsageTitle: string;
  tokenUsageError: string;
  detailsTitle: string;
  usageOverview: string;
  fiveHourUsage: string;
  weekUsage: string;
  remainingSuffix: (value: string) => string;
  resetTime: string;
  resetCreditsTitle: string;
  resetCreditsAvailable: (count: number | null) => string;
  resetCreditsExpiresAt: string;
  resetCreditsExpand: (hiddenCount: number) => string;
  resetCreditsCollapse: string;
  planType: string;
  recentSwitches: string;
  switchRecordAction: string;
  noSwitchRecords: string;
  fromPrefix: string;
  quickActions: string;
  reauthorize: string;
  warmup: string;
  warming: string;
  exportAccount: string;
  exportAll: string;
  deleteAccount: string;
  switchAccount: string;
  edit: string;
  save: string;
  cancel: string;
  noMatchesTitle: string;
  noMatchesDescription: string;
  emptyValue: string;
  filterEnabled: string;
  filterDisabled: string;
  filterNormal: string;
  filterDegraded: string;
  stateEnabled: string;
  stateDisabled: string;
  fingerprintNormal: string;
  fingerprintDegraded: string;
  fingerprintFallback: string;
  fingerprintUncertain: string;
  fingerprintUntested: string;
  fingerprintSkipped: string;
  fingerprintProbing: string;
  fingerprintError: string;
  fingerprintAction: string;
  fingerprintSectionTitle: string;
  fingerprintTargetModel: string;
  fingerprintDetectedModel: string;
  fingerprintConfidence: string;
  fingerprintTtft: string;
  fingerprintCheckedAt: string;
  fingerprintCheckedPrefix: string;
  fingerprintEmpty: (models: string[]) => string;
  fingerprintConfigureModels: string;
  fingerprintProbeModelsLabel: string;
  fingerprintFallbackModelsLabel: string;
  fingerprintCustomModelPlaceholder: string;
  fingerprintAddModel: string;
  fingerprintResetDefault: string;
  fingerprintClearModels: string;
  fingerprintNotInBank: string;
  fingerprintNextRecovery: string;
  fingerprintAutoDisabledHint: string;
  fingerprintSoftDegraded: string;
  fingerprintLongContextSoftDegraded: string;
  fingerprintEffortMismatch: string;
  fingerprintModelMismatch: string;
  fingerprintAlertUntilPrefix: string;
  fingerprintClearAlertAction: string;
  enableToggleLabel: string;
};

export type AccountsGridProps = {
  accountFingerprints?: Record<string, AccountFingerprintSummary>;
  accountSentinelAlerts?: Record<string, AccountSentinelAlert>;
  onClearAccountSentinelAlert?: (accountKey: string) => Promise<void>;
  fingerprintProbeModels?: string[];
  fingerprintFallbackModels?: string[];
  fingerprintProbeModelOptions?: FingerprintProbeModelOption[];
  savingFingerprintModels?: boolean;
  onUpdateFingerprintProbeModels?: (models: string[]) => void;
  onUpdateFingerprintFallbackModels?: (models: string[]) => void;
  probingAccountKeys?: string[];
  probingAllFingerprints?: boolean;
  onProbeFingerprints?: (accounts?: AccountSummary[]) => Promise<void>;
  resettingAccountId?: string | null;
  onUseResetCredit?: (account: AccountSummary, creditId: string) => Promise<boolean>;
  accountOrder?: string[];
  orderingAccounts?: boolean;
  onMoveAccount?: (account: AccountSummary, direction: -1 | 1) => void;
  onSmartSwitch: () => void;
  smartSwitching: boolean;
  accounts: AccountSummary[];
  loading: boolean;
  usageRefreshing: boolean;
  showInitialUsageRefresh: boolean;
  usageRefreshError: string | null;
  exportingAccounts: boolean;
  authBusy: boolean;
  switchingId: string | null;
  warmingAccountId: string | null;
  renamingAccountId: string | null;
  pendingDeleteId: string | null;
  onExportAll: () => void;
  onExport: (account: AccountSummary) => void;
  onReauthorize: (account: AccountSummary) => void;
  onEditApiAccount: (account: AccountSummary) => void;
  onWarmup: (account: AccountSummary) => Promise<boolean>;
  onRename: (account: AccountSummary, label: string) => Promise<boolean>;
  onToggleApiProxy: (
    account: AccountSummary,
    enabled: boolean,
  ) => Promise<boolean>;
  onSwitch: (account: AccountSummary) => Promise<boolean>;
  onDelete: (account: AccountSummary) => void;
};
