/**
 * **预检结果**：按下导入之前，面板到底能确定哪三件事。
 *
 * 这个区块的全部价值在于「诚实」：本仓反复强调的原则是「空 ≠ 失败」，而这里是它的一个
 * 变体 —— **「不知道」也要说出来，并且解释为什么不知道**。宿主没有预检命令，所以份数、
 * 目标目录、会不会覆盖这三件事里，前两件只能靠规则推出、第三件由宿主的拒绝行为本身
 * 保证。把它们写成三行静态事实，比留一片空白更接近事实。
 *
 * 它只读一个值：宿主这次拒绝时报告的路径（没有就为 `null`）。其余全是常量文字，
 * 所以它不需要也不该知道任何 client。
 */
export interface ImportPreflightProps {
  /** 宿主拒绝「目录已存在」时它真正检查过的路径；其余情况为 `null`。 */
  readonly rejectedPath: string | null;
}

export function ImportPreflight({ rejectedPath }: ImportPreflightProps) {
  return (
    <div className="transfer-preflight" data-testid="world-import-preflight">
      <p className="transfer-preflight__title">导入前能确定的三件事</p>
      <dl className="transfer-preflight__list">
        <dt>几份文件</dt>
        <dd data-testid="world-import-preflight-count">
          导入前读不到。宿主没有预检命令（<code>src-tauri/src/lib.rs</code> 的{' '}
          <code>generate_handler!</code> 里只有导入本身），所以份数只能由导入后报告的{' '}
          <code>file_count</code> 给出：要么导入成功并拿到数字，要么被拒绝、一个文件都没写。
        </dd>
        <dt>落到哪个目录</dt>
        <dd data-testid="world-import-preflight-target">
          <code>宿主数据目录/worlds/&lt;world_id&gt;</code>。这里的 <code>world_id</code>{' '}
          来自导出清单，不是当前打开的世界，所以导入会装出<b>另一个</b>世界，而不是改这一个。
        </dd>
        <dt>会不会覆盖已存在的世界</dt>
        <dd data-testid="world-import-overwrite">
          <strong>不会覆盖。</strong> 目标目录一旦已存在，宿主直接以 <code>INVALID_ARGUMENT</code>{' '}
          拒绝（<code>already exists at …; delete it before importing</code>），并把那份目录原样留在盘上：
          要重新导入，得先自己删掉它。半途失败时宿主会清掉自己写了一半的目录，不留残骸。
        </dd>
      </dl>
      {/* 「这次拒绝检查的是哪个目录」只在真被拒绝时才有 —— 没有就什么都不渲染，
          这不是缺数据，是这次还没有发生拒绝。 */}
      {rejectedPath === null ? null : (
        <p className="transfer-preflight__rejected" data-testid="world-import-rejected-path">
          宿主这次拒绝时检查的目录：<code>{rejectedPath}</code>
        </p>
      )}
    </div>
  );
}
