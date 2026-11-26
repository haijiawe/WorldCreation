import { useCallback, useRef, useState } from 'react';

import type { NarrativeBatch } from '../narrative/client';

import type { GrowthClient } from './client';

import { explainGrowthError, type GrowthFailure } from './errors';

import {
  filterByQuality,
  qualityFilterNote,
  qualityRangeOf,
  QUALITY_PLACEHOLDER_LABEL,
  REDACTION_EXPORT_LABEL,
  rangeIsInverted,
  SAMPLE_PAGE_LIMIT,
  samplesFromBatch,
  SUBJECT_UNAVAILABLE_LABEL,
  type GrowthSample,
} from './samples';

import './growth.css';

/**
 * 读一页样本流，并把每个字段的来路如实标出来。
 *
 * # 为什么不是“加载面板就自动读”
 *
 * 成长面板其余部分只在用户点按钮时才碰宿主（`GrowthPanel.tsx` 的导出按钮，测试里还专门钉住“挂载
 * 不调用 export”）。样本流跟着这条纪律走：进来先显示 idle，点了“读一页样本流”才 invoke。这样
 * 打开页面不会平白产生一次读盘，也不会在用户没要求时把叙事正文拉进浏览器。
 *
 * # 为什么可能整块不在
 *
 * 宿主命令表里**没有**“按样本读成长档案”的命令（`apps/studio/src-tauri/src/lib.rs:203` 只有
 * `growth_export`）。这一页只能复用已注册的 `narrative_query`（`lib.rs:181`），所以能不能读取决于
 * 注入的 client 有没有 `readSamples`。没有的时候这一块显示“这个宿主不提供逐样本读取”并说清原因，
 * 而不是摆一个点了没反应的按钮，或者用别的东西冒充样本。
 */
export interface GrowthSampleStreamProps {
  readonly client: GrowthClient;
  readonly worldId: string | null;
}

type StreamState =
  | { readonly kind: 'idle' }
  | { readonly kind: 'busy' }
  | { readonly kind: 'ready'; readonly batch: NarrativeBatch; readonly samples: readonly GrowthSample[] }
  | { readonly kind: 'failed'; readonly failure: GrowthFailure };

export function GrowthSampleStream({ client, worldId }: GrowthSampleStreamProps) {
  const readSamples = client.readSamples;
  const [state, setState] = useState<StreamState>({ kind: 'idle' });
  const [minRaw, setMinRaw] = useState('');
  const [maxRaw, setMaxRaw] = useState('');
  // 单调 token：晚到的旧响应不能盖掉新请求的结果（与 `useCards` 的两次读同一手法）。
  const token = useRef(0);

  const load = useCallback(async () => {
    if (readSamples === undefined) {
      return;
    }
    const mine = token.current + 1;
    token.current = mine;
    setState({ kind: 'busy' });
    try {
      const batch = await readSamples(worldId, SAMPLE_PAGE_LIMIT);
      if (token.current !== mine) {
        return;
      }
      setState({ kind: 'ready', batch, samples: samplesFromBatch(batch) });
    } catch (value) {
      if (token.current !== mine) {
        return;
      }
      setState({ kind: 'failed', failure: explainGrowthError(value) });
    }
  }, [readSamples, worldId]);

  const scopeNote = (
    <p className="hint" data-testid="growth-samples-scope">
      这一页读的是叙事库本身（命令 <code>narrative_query</code>，{' '}
      <code>apps/studio/src-tauri/src/lib.rs:181</code>）：tick、序号、正文、哈希校验状态都是真的。
      导出走的是另一条路——它只写 subject 是 living being 的行（
      <code>crates/app-api/src/growth.rs:195-236</code>），而界面拿不到“哪一行是谁的”（
      <code>crates/app-api/src/narrative.rs:256-258</code> 的 DTO 故意不带 subject），所以这里的角色列
      只能写“{SUBJECT_UNAVAILABLE_LABEL}”。真正的名称替换发生在训练侧的 7 条规则里（
      <code>services/training/worldcreation_training/redact.py:65-73</code>），导出环节不做脱敏。
    </p>
  );

  // 宿主没有逐样本命令，或注入的 client 没实现：说清“没有”，不留一个假按钮。
  if (readSamples === undefined) {
    return (
      <div className="growth__samples" data-testid="growth-samples">
        <h3>样本流</h3>
        <p className="panel__note" data-testid="growth-samples-unavailable">
          这个宿主不提供逐样本读取：命令表里只有 <code>growth_export</code>（
          <code>apps/studio/src-tauri/src/lib.rs:203</code>），它回的是“写了几条”的汇总，不含逐行
          字段；命令表里没有“按样本读成长档案”这一条。要在这里逐行看样本，需要宿主先注册这样一个
          只读命令——在那之前这里不显示任何样本，也不拿别的东西顶替。
        </p>
        {scopeNote}
      </div>
    );
  }

  const range = qualityRangeOf(minRaw, maxRaw);
  const samples = state.kind === 'ready' ? state.samples : [];
  const filtered = filterByQuality(samples, range);
  const noWorld = worldId === null;

  return (
    <div className="growth__samples" data-testid="growth-samples">
      <h3>样本流</h3>

      <div className="growth__samples-actions">
        <button
          type="button"
          className="button"
          data-testid="growth-samples-load"
          onClick={() => {
            void load();
          }}
          disabled={state.kind === 'busy' || noWorld}
        >
          {state.kind === 'busy' ? '正在读取…' : '读一页样本流'}
        </button>
        <span className="hint" data-testid="growth-samples-limit">
          一次最多读 {SAMPLE_PAGE_LIMIT} 行（<code>narrative_query</code> 的默认页大小是 {SAMPLE_PAGE_LIMIT}
          ）。
        </span>
      </div>

      {noWorld ? (
        <p className="hint" data-testid="growth-samples-no-world">
          先选中一个世界：样本流读的是当前世界的叙事库，没有世界就没有可读的行。
        </p>
      ) : null}

      {scopeNote}

      {state.kind === 'idle' ? (
        <p className="panel__state" data-testid="growth-samples-idle">
          还没读。点「读一页样本流」才会去宿主拿数据。
        </p>
      ) : null}

      {state.kind === 'busy' ? (
        <p className="panel__state" data-testid="growth-samples-busy">
          正在读这一页样本…
        </p>
      ) : null}

      {state.kind === 'failed' ? (
        <div className="state-card state-card--danger" data-testid="growth-samples-error">
          <h3 data-testid="growth-samples-error-title">{state.failure.title}</h3>
          <p data-testid="growth-samples-error-explanation">{state.failure.explanation}</p>
          <p data-testid="growth-samples-error-recovery">{state.failure.recovery}</p>
          <p className="hint" data-testid="growth-samples-error-detail">
            {state.failure.detail}
          </p>
          <button
            type="button"
            className="button"
            data-testid="growth-samples-retry"
            onClick={() => {
              void load();
            }}
          >
            重试
          </button>
        </div>
      ) : null}

      {state.kind === 'ready' ? (
        <>
          <p
            className="growth__samples-summary"
            data-testid="growth-samples-summary"
            data-read={state.samples.length}
            data-total={state.batch.total}
            data-truncated={state.batch.truncated ? 'true' : 'false'}
          >
            读到 {state.samples.length} 行；叙事库这个世界的总数是 {state.batch.total} 行
            {state.batch.truncated ? '（这一页是前缀，不是全部）' : '（这一页就是全部）'}。
          </p>

          {state.batch.truncated ? (
            <p className="hint" data-testid="growth-samples-truncated">
              还有更多行没读进来：界面只显示这一页，想多看就再点一次（当前没有翻页，读到的永远是前{' '}
              {SAMPLE_PAGE_LIMIT} 行）。
            </p>
          ) : null}

          {state.samples.length === 0 ? (
            <p className="panel__state" data-testid="growth-samples-empty">
              这一页没有行：这个世界的叙事库是空的，或者这一刻还什么都没发生。空不代表导出坏了。
            </p>
          ) : (
            <>
              <div className="growth__samples-filter">
                <label htmlFor="growth-samples-min">质量下界</label>
                <input
                  id="growth-samples-min"
                  type="number"
                  step="0.1"
                  min="0"
                  max="1"
                  data-testid="growth-samples-min"
                  value={minRaw}
                  onChange={(event) => setMinRaw(event.target.value)}
                  disabled={state.kind !== 'ready'}
                />
                <label htmlFor="growth-samples-max">质量上界</label>
                <input
                  id="growth-samples-max"
                  type="number"
                  step="0.1"
                  min="0"
                  max="1"
                  data-testid="growth-samples-max"
                  value={maxRaw}
                  onChange={(event) => setMaxRaw(event.target.value)}
                  disabled={state.kind !== 'ready'}
                />
                <span className="hint" data-testid="growth-samples-filter-count">
                  命中 {filtered.length} / {state.samples.length} 行
                  {rangeIsInverted(range) ? '（区间不成立）' : ''}
                </span>
              </div>
              <p className="hint" data-testid="growth-samples-filter-note">
                {qualityFilterNote(range, state.samples.length, filtered.length)}
              </p>

              {filtered.length === 0 ? (
                <p className="panel__state" data-testid="growth-samples-filter-empty">
                  这一页里没有落在这个区间内的样本。质量目前只有一个值，所以区间不包含它时必然为空。
                </p>
              ) : (
                <ol className="growth__sample-list" data-testid="growth-samples-list">
                  {filtered.map((sample, index) => (
                    <SampleRow key={sample.key} sample={sample} index={index} />
                  ))}
                </ol>
              )}
            </>
          )}
        </>
      ) : null}
    </div>
  );
}

/** 一行样本：每个字段都带 testid，测试才能逐个钉住“显示的是不是真值”。 */
function SampleRow({ sample, index }: { readonly sample: GrowthSample; readonly index: number }) {
  return (
    <li
      className="growth__sample"
      data-testid={`growth-sample-${index}`}
      data-intact={sample.intact ? 'true' : 'false'}
      data-quality-placeholder={sample.qualityIsPlaceholder ? 'true' : 'false'}
    >
      <div className="growth__sample-head">
        <span data-testid={`growth-sample-tick-${index}`}>tick {sample.tick}</span>
        <span className="hint" data-testid={`growth-sample-sequence-${index}`}>
          序号 {sample.sequence}
        </span>
        <span className="hint" data-testid={`growth-sample-proposal-${index}`}>
          {sample.proposalId}
        </span>
      </div>
      <dl className="facts">
        <div className="facts__row">
          <dt>角色</dt>
          <dd data-testid={`growth-sample-subject-${index}`}>{SUBJECT_UNAVAILABLE_LABEL}</dd>
        </div>
        <div className="facts__row">
          <dt>质量</dt>
          <dd data-testid={`growth-sample-quality-${index}`}>
            {sample.quality}（{QUALITY_PLACEHOLDER_LABEL}）
          </dd>
        </div>
        <div className="facts__row">
          <dt>脱敏</dt>
          <dd data-testid={`growth-sample-redaction-${index}`}>{REDACTION_EXPORT_LABEL}</dd>
        </div>
      </dl>
      <p className="growth__sample-text" data-testid={`growth-sample-text-${index}`}>
        {sample.text}
      </p>
      <p className="hint" data-testid={`growth-sample-intact-${index}`}>
        {sample.intact
          ? '存储侧校验：正文与 text_hash 对得上。'
          : '存储侧校验：正文与 text_hash 对不上（数据问题，不是世界不一致）。'}
      </p>
    </li>
  );
}
