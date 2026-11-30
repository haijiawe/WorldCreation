/**
 * 审批页：一个进程级的面，作为独立导航标签挂载。
 *
 * # 为什么它是页面，而不是世界页面上的一个面板
 *
 * 这个队列不属于任何一个世界。`approval_list` 只接受 `limit`，别的什么都不收——没有
 * `world_id`——`approval_submit` 也没有世界字段；这些行存放在
 * `<data_dir>/agent/` 下的审批数据库, which outlives any one save. Mounting the panel inside
 * `WorldPanels` 会把它绑成「选中了一个世界」，那么没有打开世界的操作者
 * （或打开的世界存盘索引是坏的）就无法回应一个确实
 * 在等待的请求，而且面板的位置会让人以为队列是所选世界的一个视图。
 *
 * 挂成标签页才是诚实的做法：只要应用在运行，队列就够得着，页面上的任何东西
 * 都不会因为所选世界变化而变化。
 */
import type { ApprovalClient } from './client';
import { ApprovalsPanel } from './ApprovalsPanel';

export interface ApprovalsPageProps {
  /** 注入的传输层；生产环境传入 Tauri 客户端，测试传入 stub。 */
  readonly client: ApprovalClient;
  /** 队列读取的初始页大小；默认值在面板内部。 */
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
