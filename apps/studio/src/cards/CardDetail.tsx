/**
 * One card's full text (JOB-0027, CAP-079).
 *
 * The rule this component exists to keep: **the text is shown verbatim**. Every text field
 * is rendered exactly as `card.json` holds it — no trimming, no ellipsis, no re-wrapping
 * into a summary, no "beautifying" the epithet or the tags. The description keeps its
 * newlines (`white-space: pre-wrap`). If a field is absent the panel says so instead of
 * inventing a value, because an invented value would look like card text and stop being
 * distinguishable from it.
 *
 * The metadata block under the text is *about* the artifact (directory, hash, whether this
 * read created it), which is why it is separated from the card's own fields.
 */
import type { ReactNode } from 'react';

import type { CharacterCard, CharacterCardReport, CharacterCardView } from './client';
import { createdByLabel } from './errors';
import type { CardDetailState } from './useCards';
import { BackpressureCard, FailureCard } from '../pages/panelStates';

export interface CardDetailProps {
  readonly state: CardDetailState;
  readonly onReload: () => void;
}

export function CardDetail({ state, onReload }: CardDetailProps) {
  return (
    <div className="cards__detail" data-testid="cards-detail">
      {state.status === 'idle' ? (
        <p className="hint" data-testid="cards-detail-idle">
          从左边选一张卡片，看它的全文。
        </p>
      ) : null}
      {state.status === 'loading' ? (
        <p className="panel__state" data-testid="cards-detail-loading" aria-live="polite">
          正在读取卡片全文…
        </p>
      ) : null}
      {state.status === 'backpressure' ? (
        <BackpressureCard panel="cards-detail" failure={state.failure} onReload={onReload} />
      ) : null}
      {state.status === 'error' ? (
        <FailureCard panel="cards-detail" failure={state.failure} onReload={onReload} />
      ) : null}
      {state.status === 'ready' ? <CardBody view={state.view} /> : null}
    </div>
  );
}

function CardBody({ view }: { readonly view: CharacterCardView }) {
  const { card, report } = view;

  return (
    <article className="card-detail" data-testid="card-detail" data-card-id={card.card_id}>
      <h3 data-testid="card-detail-name">{card.name}</h3>

      {/* 摘要：抽屉要求「全部字段 + 摘要」。摘要是**统计出来**的，不是正文的替代品，所以它单独
          一块、样式也与正文分开，避免读者把压缩过的句子当成卡片自己的话。 */}
      <dl className="facts card-detail__summary" data-testid="card-detail-summary">
        <FactRow label="摘要">
          <span data-testid="card-detail-summary-line">{summaryLine(card)}</span>
        </FactRow>
        <FactRow label="正文规模">
          <span data-testid="card-detail-summary-size">{summarySize(card.description)}</span>
        </FactRow>
        <FactRow label="标签 / 警告">
          <span data-testid="card-detail-summary-counts">
            {card.tags.length} 个标签 · {report.warnings.length} 条警告
          </span>
        </FactRow>
      </dl>
      <p className="hint" data-testid="card-detail-summary-note">
        摘要按卡片字段统计得来，不是正文的替代品：正文在下面逐字给出，不截断。
      </p>

      <dl className="facts">
        <FactRow label="称号/原型">
          <span data-testid="card-detail-epithet">
            {card.epithet === null ? '（没有称号）' : card.epithet}
          </span>
        </FactRow>
        <FactRow label="创建来源">
          <span data-testid="card-detail-created-by">
            {createdByLabel(card.created_by)}（<code>{card.created_by}</code>）
          </span>
        </FactRow>
        <FactRow label="绑定人物">
          <span data-testid="card-detail-being">
            {card.being_id === null ? (
              '未绑定人物'
            ) : (
              <code className="facts__path">{card.being_id}</code>
            )}
          </span>
        </FactRow>
        <FactRow label="card_id">
          <code className="facts__path" data-testid="card-detail-card-id">
            {card.card_id}
          </code>
        </FactRow>
        <FactRow label="schema_version">
          <span className="facts__u64" data-testid="card-detail-schema-version">
            {card.schema_version}
          </span>
        </FactRow>
      </dl>

      <h4>正文</h4>
      <p className="card-detail__description" data-testid="card-detail-description">
        {card.description}
      </p>
      <p className="hint" data-testid="card-detail-verbatim-note">
        以上正文逐字来自卡片文件，不截断、不改写、不补全。
      </p>

      <h4>标签</h4>
      {card.tags.length === 0 ? (
        <p className="hint" data-testid="card-detail-no-tags">
          这张卡片没有标签。
        </p>
      ) : (
        <ul className="card-detail__tags" data-testid="card-detail-tags">
          {card.tags.map((tag) => (
            <li key={tag}>
              <code>{tag}</code>
            </li>
          ))}
        </ul>
      )}

      <ReportFacts report={report} />
    </article>
  );
}

function ReportFacts({ report }: { readonly report: CharacterCardReport }) {
  return (
    <>
      <h4>这份导出物</h4>
      <dl className="facts" data-testid="card-detail-report">
        <FactRow label="export_kind">
          <code data-testid="card-detail-export-kind">{report.export_kind}</code>
        </FactRow>
        <FactRow label="directory">
          <code className="facts__path" data-testid="card-detail-directory">
            {report.directory}
          </code>
        </FactRow>
        <FactRow label="content_hash">
          <code className="facts__path" data-testid="card-detail-content-hash">
            {report.content_hash}
          </code>
        </FactRow>
        <FactRow label="本次读取">
          <span data-testid="card-detail-created">
            {report.created ? '刚写入' : '已存在，内容一致'}
          </span>
        </FactRow>
        <FactRow label="警告">
          {report.warnings.length === 0 ? (
            <span data-testid="card-detail-no-warnings">没有警告</span>
          ) : (
            <span data-testid="card-detail-warnings">
              {report.warnings.map((warning) => (
                <code key={warning} className="badge badge--warn">
                  {warning}
                </code>
              ))}
            </span>
          )}
        </FactRow>
        <FactRow label="correlation id">
          <code className="correlation__value" data-testid="card-detail-correlation">
            {report.correlation_id}
          </code>
        </FactRow>
      </dl>
    </>
  );
}

function FactRow({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="facts__row">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/**
 * One-line summary of a card.
 *
 * Only fields the card actually holds are joined: a missing epithet is left out rather than filled
 * with a placeholder, because a placeholder in a summary would look like card text — the exact
 * confusion the verbatim rule exists to prevent.
 */
function summaryLine(card: CharacterCard): string {
  const parts: string[] = [card.name];
  if (card.epithet !== null) {
    parts.push(card.epithet);
  }
  parts.push(createdByLabel(card.created_by));
  parts.push(card.being_id === null ? '未绑定人物' : '已绑定人物');
  return parts.join(' · ');
}

/**
 * Size of the body, for the drawer's summary.
 *
 * Paragraphs are counted by blank-line separation and characters are counted after trimming: leading
 * and trailing whitespace is layout, not content, and counting it would make two cards that read
 * identically report different sizes. Code points (`[...text]`) rather than UTF-16 units, so one
 * Chinese character is one character.
 */
export function summarySize(description: string): string {
  const paragraphs = description.split(/\n\s*\n/).filter((part) => part.trim() !== '').length;
  const chars = [...description.trim()].length;
  return `${paragraphs} 段 · ${chars} 字符`;
}