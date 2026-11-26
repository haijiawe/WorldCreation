/**
 * 一个实体的履历面板（JOB-0109）。
 *
 * ## 它回答什么
 *
 * 「这件东西经历过什么」——按 tick 倒序把该实体的事件逐条列出来。数据来自宿主命令
 * `entity_history`，一行一个 tick，行上的地点是**事件发生地**，不是实体此刻的位置。
 *
 * ## 三种「没有行」必须分得开
 *
 * 1. `rows` 非空：照常列。
 * 2. `rows` 为空且 `notes` 里有中文说明：那段历史**没被记下来**（物质实体尤其如此，
 *    仿真改了地块/建筑却不写事件），文案是「还没记到它做过什么事」。
 * 3. 请求失败：读出问题，带宿主给的原因码。这里绝不把失败画成空列表——那会让读者
 *    以为「它确实什么都没做过」。
 *
 * `notes` 与 `coverage` 都照实显示：宿主说了「这一段没记」，界面就必须说出来，而不是
 * 只在后台日志里躺着。
 */
import { useEffect, useRef, useState } from 'react';

import type { EntityHistoryDto } from '@worldcreation/contracts';

import type { EntityHistoryClient } from '../state/history/client';
import { HistoryReadError } from '../state/history/client';
import './map.css';

/** 一次读取的状态：读到、正在读、读不出来；`ready` 里还可能是空历史。 */
type HistoryPhase =
  | { readonly status: 'loading' }
  | { readonly status: 'ready'; readonly history: EntityHistoryDto }
  | { readonly status: 'error'; readonly message: string; readonly reason: string | null };

export interface EntityHistoryPanelProps {
  /** 实体所在的世界，宿主命令的第一个参数；缺了就是读不出来。 */
  readonly worldId: string;
  /** 要查的实体，base32。 */
  readonly entityId: string;
  /** 界面上显示的名字（查不到名字时调用方已经退化成 id）。 */
  readonly entityName: string;
  /** 传输层；没给就说明这一处不支持查履历，面板直接说读不出来。 */
  readonly client?: EntityHistoryClient;
  /** 关掉面板。 */
  readonly onClose: () => void;
  /** 请求多少行；不传由宿主补 100。 */
  readonly limit?: number;
}

/** 把一次失败翻成一句人话，尽量带上宿主的原因码。 */
function explain(error: unknown): { message: string; reason: string | null } {
  if (error instanceof HistoryReadError) {
    return { message: error.message, reason: error.reason };
  }
  if (error instanceof Error) {
    return { message: error.message, reason: null };
  }
  return { message: String(error), reason: null };
}

export function EntityHistoryPanel({
  worldId,
  entityId,
  entityName,
  client,
  onClose,
  limit,
}: EntityHistoryPanelProps) {
  const [phase, setPhase] = useState<HistoryPhase>({ status: 'loading' });
  // 同一个面板可能被换着实体复用（点了另一个人）：晚到的旧回答不许盖住新的。
  const tokenRef = useRef(0);

  useEffect(() => {
    const token = (tokenRef.current += 1);
    if (client === undefined) {
      setPhase({
        status: 'error',
        message: '这一处没有接上履历读口，所以读不出来。',
        reason: null,
      });
      return undefined;
    }
    setPhase({ status: 'loading' });
    void (async () => {
      try {
        // world_id 每次显式传：客户端可以不带绑定世界，桩客户端则必须拿到它。
        const history = await client.history(entityId, { worldId, limit });
        if (tokenRef.current !== token) {
          return;
        }
        setPhase({ status: 'ready', history });
      } catch (error) {
        if (tokenRef.current !== token) {
          return;
        }
        const explained = explain(error);
        setPhase({ status: 'error', message: explained.message, reason: explained.reason });
      }
    })();
    return undefined;
  }, [client, worldId, entityId, limit]);

  return (
    <section
      className="loc-history"
      data-testid="entity-history"
      data-entity-id={entityId}
      aria-label={entityName + ' 的履历'}
    >
      <header className="loc-history__head">
        <h4 className="loc-history__title">{entityName} 的履历</h4>
        <button
          type="button"
          className="loc-history__close"
          data-testid="entity-history-close"
          onClick={onClose}
        >
          收起
        </button>
      </header>

      {phase.status === 'loading' ? (
        <p className="loc-history__gap" data-testid="entity-history-loading">
          正在读它的履历…
        </p>
      ) : phase.status === 'error' ? (
        <p className="loc-history__error" data-testid="entity-history-error">
          履历读不出来：{phase.message}
          {phase.reason === null ? '' : '（原因码 ' + phase.reason + '）'}
        </p>
      ) : (
        <HistoryBody history={phase.history} />
      )}
    </section>
  );
}

/** 读成功之后的正文：说明、行、以及「还有更早的」提示。 */
function HistoryBody({ history }: { readonly history: EntityHistoryDto }) {
  return (
    <>
      {history.notes.length === 0 ? null : (
        <ul className="loc-history__notes" data-testid="entity-history-notes">
          {history.notes.map((note) => (
            <li className="loc-history__note" key={note}>
              {note}
            </li>
          ))}
        </ul>
      )}

      {history.rows.length === 0 ? (
        <p className="loc-history__gap" data-testid="entity-history-empty">
          还没记到它做过什么事。
        </p>
      ) : (
        <ol className="loc-history__rows" data-testid="entity-history-rows">
          {history.rows.map((row, index) => (
            <li
              className="loc-history__row"
              key={row.tick + ':' + (row.sequence === null ? 'state' : String(row.sequence)) + ':' + String(index)}
              data-testid={'entity-history-row-' + String(index)}
              data-source={row.source}
            >
              <span className="loc-history__tick">tick {row.tick}</span>
              <span className="loc-history__kind">{row.kind_name}</span>
              <span className="loc-history__summary">{row.summary}</span>
              {row.place_name === null ? null : (
                <span className="loc-history__place">在 {row.place_name}</span>
              )}
            </li>
          ))}
        </ol>
      )}

      {history.truncated ? (
        <p className="loc-history__gap" data-testid="entity-history-truncated">
          只列出最近 {history.returned} 行（上限 {history.limit}）；更早的还在，但这次没取。
        </p>
      ) : null}
    </>
  );
}
