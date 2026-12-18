import { useState } from "react";
import type { AccountSummary, ApiProxyAccountPool } from "../../types/app";
import { ActionMenu } from "../ui/ActionMenu";
import { uiCopy } from "../../i18n/uiCopy";
import { ProxyHelpTip } from "./ProxyHelpTip";
import type { ApiProxyWorkspace } from "./useApiProxyWorkspace";

function uniqueAccountsByKey(accounts: AccountSummary[]): AccountSummary[] {
  const seen = new Set<string>();
  const result: AccountSummary[] = [];
  for (const account of accounts) {
    if (!account.accountKey || seen.has(account.accountKey)) {
      continue;
    }
    seen.add(account.accountKey);
    result.push(account);
  }
  return result;
}

function generatePoolId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `pool-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

export function ProxyAccountPools({
  workspace,
}: {
  workspace: ApiProxyWorkspace;
}) {
  const {
    accounts,
    accountPools,
    apiProxyKeys,
    savingSettings,
    onUpdateAccountPools,
    proxyCopy,
    locale,
  } = workspace;
  const [newPoolName, setNewPoolName] = useState("");
  const [nameDrafts, setNameDrafts] = useState<Record<string, string>>({});
  const uniqueAccounts = uniqueAccountsByKey(accounts);

  const handleCreatePool = () => {
    const trimmed = newPoolName.trim();
    if (!trimmed) {
      return;
    }
    const nextPool: ApiProxyAccountPool = {
      id: generatePoolId(),
      name: trimmed,
      accountKeys: [],
    };
    setNewPoolName("");
    void onUpdateAccountPools([...accountPools, nextPool]);
  };

  const commitPoolName = (pool: ApiProxyAccountPool) => {
    const nextName = (nameDrafts[pool.id] ?? pool.name).trim();
    if (!nextName) {
      setNameDrafts((drafts) => ({ ...drafts, [pool.id]: pool.name }));
      return;
    }
    setNameDrafts((drafts) => ({ ...drafts, [pool.id]: nextName }));
    if (nextName !== pool.name) {
      void onUpdateAccountPools(
        accountPools.map((item) =>
          item.id === pool.id ? { ...item, name: nextName } : item,
        ),
      );
    }
  };

  const togglePoolMember = (
    pool: ApiProxyAccountPool,
    accountKey: string,
    checked: boolean,
  ) => {
    const current = pool.accountKeys;
    const nextKeys = checked
      ? current.includes(accountKey)
        ? current
        : [...current, accountKey]
      : current.filter((item) => item !== accountKey);
    void onUpdateAccountPools(
      accountPools.map((item) =>
        item.id === pool.id ? { ...item, accountKeys: nextKeys } : item,
      ),
    );
  };

  const deletePool = (poolId: string) => {
    void onUpdateAccountPools(
      accountPools.filter((item) => item.id !== poolId),
    );
  };

  return (
    <article className="proxyDetailCard proxyKeyManagerCard">
      <div className="proxyKeyManagerHeader">
        <div className="proxyKeyManagerIntro">
          <div className="proxyKeyTitleRow">
            <span className="proxyLabel">{proxyCopy.accountPoolsTitle}</span>
            <ProxyHelpTip label={proxyCopy.accountPoolsHelpLabel}>
              {proxyCopy.accountPoolsHelp}
            </ProxyHelpTip>
          </div>
          <strong>{accountPools.length}</strong>
        </div>
        <div className="proxyKeyCreateRow">
          <input
            className="proxyKeyInput"
            value={newPoolName}
            onChange={(event) => setNewPoolName(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                handleCreatePool();
              }
            }}
            placeholder={proxyCopy.accountPoolsNamePlaceholder}
            disabled={savingSettings}
          />
          <button
            type="button"
            className="primary"
            disabled={savingSettings || newPoolName.trim().length === 0}
            onClick={handleCreatePool}
          >
            {proxyCopy.accountPoolsCreateAction}
          </button>
        </div>
      </div>

      {accountPools.length === 0 ? (
        <div className="proxyModelEmptyState">{proxyCopy.accountPoolsEmpty}</div>
      ) : (
        <div className="proxyKeyList">
          {accountPools.map((pool) => {
            const boundKeyCount = apiProxyKeys.filter(
              (key) => key.accountPoolId === pool.id,
            ).length;
            return (
              <section key={pool.id} className="proxyKeyItem">
                <div className="proxyKeyItemHeader">
                  <label className="proxyKeyNameField">
                    <span>{proxyCopy.keyNameLabel}</span>
                    <input
                      className="proxyKeyInput"
                      value={nameDrafts[pool.id] ?? pool.name}
                      disabled={savingSettings}
                      onChange={(event) => {
                        const value = event.currentTarget.value;
                        setNameDrafts((drafts) => ({
                          ...drafts,
                          [pool.id]: value,
                        }));
                      }}
                      onBlur={() => commitPoolName(pool)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") {
                          event.currentTarget.blur();
                        }
                        if (event.key === "Escape") {
                          setNameDrafts((drafts) => ({
                            ...drafts,
                            [pool.id]: pool.name,
                          }));
                          event.currentTarget.blur();
                        }
                      }}
                    />
                  </label>
                  <span className="proxyInlineLabel">
                    {proxyCopy.accountPoolsBoundKeysLabel}: {boundKeyCount}
                  </span>
                  <ActionMenu
                    label={`${pool.name} · ${uiCopy(locale).more}`}
                    items={[
                      {
                        label: proxyCopy.accountPoolsDelete,
                        danger: true,
                        disabled: savingSettings,
                        action: () => deletePool(pool.id),
                      },
                    ]}
                  />
                </div>
                <div className="proxyKeyBindingBlock">
                  <span className="proxyInlineLabel">
                    {proxyCopy.accountPoolsMembersLabel} ({pool.accountKeys.length})
                  </span>
                  {uniqueAccounts.length === 0 ? (
                    <div className="proxyModelEmptyState">
                      {proxyCopy.accountPoolsEmptyAccounts}
                    </div>
                  ) : (
                    <div className="proxyKeyChipList">
                      {uniqueAccounts.map((account) => {
                        const checked = pool.accountKeys.includes(
                          account.accountKey,
                        );
                        const fiveHourRemaining =
                          account.usage?.fiveHour != null
                            ? `${Math.max(0, Math.round(100 - account.usage.fiveHour.usedPercent))}%`
                            : null;
                        return (
                          <label
                            key={account.accountKey}
                            className="proxyKeyChip"
                          >
                            <input
                              type="checkbox"
                              checked={checked}
                              disabled={savingSettings}
                              onChange={(event) =>
                                togglePoolMember(
                                  pool,
                                  account.accountKey,
                                  event.currentTarget.checked,
                                )
                              }
                            />
                            <span>
                              {account.label}
                              {fiveHourRemaining ? ` (${fiveHourRemaining})` : ""}
                            </span>
                          </label>
                        );
                      })}
                    </div>
                  )}
                </div>
              </section>
            );
          })}
        </div>
      )}
    </article>
  );
}
