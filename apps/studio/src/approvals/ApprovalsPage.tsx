/**
 * The approvals page: one process-wide surface, mounted as its own navigation tab.
 *
 * # Why this is a page and not a panel on the world page
 *
 * The queue does not belong to a world. `approval_list` takes `limit` and nothing else — no
 * `world_id` — and `approval_submit` has no world field either; the rows live in
 * `<data_dir>/agent/` 下的审批数据库, which outlives any one save. Mounting the panel inside
 * `WorldPanels` would have tied it to "a world is selected", so an operator with no world open
 * (or with a world whose save index is broken) could not answer a request that is genuinely
 * waiting, and the panel's position would have claimed the queue was a view of the selected world.
 *
 * A tab is the honest mount: the queue is reachable whenever the app runs, and nothing on the page
 * changes when the selected world does.
 */
import type { ApprovalClient } from './client';
import { ApprovalsPanel } from './ApprovalsPanel';

export interface ApprovalsPageProps {
  /** Injected transport; production passes the Tauri client, tests pass a stub. */
  readonly client: ApprovalClient;
  /** Initial page size for the queue read; defaults inside the panel. */
  readonly limit?: number;
}

export function ApprovalsPage({ client, limit }: ApprovalsPageProps) {
  return (
    <main id="studio-main" tabIndex={-1} className="studio__page" data-testid="approvals-page">
      <header className="studio__header">
        <p className="studio__kicker">治理</p>
        <h1>审批队列</h1>
        <p className="studio__subtitle">
          进程级队列 · <code>approval_list</code> / <code>approval_submit</code> /{' '}
          <code>approval_decide</code>
        </p>
      </header>
      {/* 标题与副标题归页面：面板不再画第二遍（`titled={false}`）。 */}
      <ApprovalsPanel client={client} limit={limit} titled={false} />
    </main>
  );
}
