import { EditorMultiSelect } from "../EditorMultiSelect";
import { Switch } from "../ui/Switch";
import type { ApiProxyWorkspace } from "./useApiProxyWorkspace";
export function ProxyRouting({ workspace }: { workspace: ApiProxyWorkspace }) {
const { loadBalanceMode, apiProxySupportedModels, savingSettings, concurrentSessionIsolation, onUpdateLoadBalanceMode, onUpdateConcurrentSessionIsolation, proxyCopy, setSequentialLimitDraft, setFiveHourMinRemainingDraft, setModelMenuOpen, loadBalanceOptions, effectiveSequentialLimit, effectiveFiveHourMinRemaining, enabledModelCount, commitSequentialLimit, commitFiveHourMinRemaining } = workspace;
return <>
      <article className="proxyDetailCard proxyBalanceCard">
        <div className="proxyBalanceHeader">
          <span className="proxyLabel">{proxyCopy.loadBalanceLabel}</span>
          <EditorMultiSelect
            className="proxyModePicker"
            options={loadBalanceOptions}
            value={loadBalanceMode}
            ariaLabel={proxyCopy.loadBalanceLabel}
            placeholder={proxyCopy.loadBalanceLabel}
            disabled={savingSettings}
            onChange={(mode) => {
              void onUpdateLoadBalanceMode(mode);
            }}
          />
        </div>

        {loadBalanceMode === "priority" ? <p>{proxyCopy.priorityDescription}</p> : null}
        {loadBalanceMode === "sequential" ? (
          <>
            <div className="proxySequentialLimit">
              <div className="proxySequentialLimitHeader">
                <span className="proxyInlineLabel">
                  {proxyCopy.sequentialFiveHourLimitLabel}
                </span>
                <strong>{effectiveSequentialLimit}%</strong>
              </div>
              <input
                className="proxyRangeInput"
                type="range"
                min={0}
                max={100}
                step={1}
                value={effectiveSequentialLimit}
                disabled={savingSettings}
                aria-label={proxyCopy.sequentialFiveHourLimitLabel}
                aria-valuetext={`${effectiveSequentialLimit}%`}
                onChange={(event) => {
                  setSequentialLimitDraft(Number(event.currentTarget.value));
                }}
                onPointerUp={(event) => {
                  commitSequentialLimit(Number(event.currentTarget.value));
                }}
                onBlur={(event) => {
                  commitSequentialLimit(Number(event.currentTarget.value));
                }}
              />
              <p>{proxyCopy.sequentialFiveHourLimitDescription}</p>
            </div>
            <div className="proxySequentialLimit">
              <div className="proxySequentialLimitHeader">
                <span className="proxyInlineLabel">
                  {proxyCopy.concurrentSessionIsolationLabel}
                </span>
                <Switch
                  label={proxyCopy.concurrentSessionIsolationLabel}
                  checked={concurrentSessionIsolation}
                  disabled={savingSettings}
                  onChange={(checked) => {
                    void onUpdateConcurrentSessionIsolation(checked);
                  }}
                />
              </div>
              <p>{proxyCopy.concurrentSessionIsolationDescription}</p>
            </div>
          </>
        ) : null}

        <div className="proxySequentialLimit">
          <div className="proxySequentialLimitHeader">
            <span className="proxyInlineLabel">
              {proxyCopy.fiveHourMinRemainingLabel}
            </span>
            <strong>
              {effectiveFiveHourMinRemaining > 0
                ? `${effectiveFiveHourMinRemaining}%`
                : proxyCopy.fiveHourMinRemainingDisabled}
            </strong>
          </div>
          <input
            className="proxyRangeInput"
            type="range"
            min={0}
            max={80}
            step={1}
            value={effectiveFiveHourMinRemaining}
            disabled={savingSettings}
            aria-label={proxyCopy.fiveHourMinRemainingLabel}
            aria-valuetext={
              effectiveFiveHourMinRemaining > 0
                ? `${effectiveFiveHourMinRemaining}%`
                : proxyCopy.fiveHourMinRemainingDisabled
            }
            onChange={(event) => {
              setFiveHourMinRemainingDraft(Number(event.currentTarget.value));
            }}
            onPointerUp={(event) => {
              commitFiveHourMinRemaining(Number(event.currentTarget.value));
            }}
            onBlur={(event) => {
              commitFiveHourMinRemaining(Number(event.currentTarget.value));
            }}
          />
          <p>{proxyCopy.fiveHourMinRemainingDescription}</p>
        </div>
      </article>

      <article className="proxyDetailCard proxyModelCard">
        <div className="proxyModelCardHeader">
          <div className="proxyModelCardCopy">
            <span className="proxyLabel">{proxyCopy.modelMenuLabel}</span>
            <strong>
              {enabledModelCount}/{apiProxySupportedModels.length || 0}
            </strong>
          </div>
          <button
            type="button"
            className="ghost proxySubmenuTrigger"
            disabled={savingSettings || apiProxySupportedModels.length === 0}
            onClick={() => setModelMenuOpen(true)}
          >
            <span>{proxyCopy.modelMenuOpen}</span>
          </button>
        </div>
      </article>

</>;
}
