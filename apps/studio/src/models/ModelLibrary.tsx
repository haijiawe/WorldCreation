/**
 * 「本会话发生过哪些下载」—— 模型**库**这一职责。
 *
 * 这一栏刻意不叫「已安装模型」：宿主没有「列出已安装模型」的命令（`lib.rs` 的
 * `generate_handler!` 里只有 `model_download*` 三条），所以任何声称知道盘上有什么的界面
 * 都是在猜。这里只能说「这次会话里发生过什么」，而这正好是面板能负责、也能验证的那部分。
 *
 * 两栏的分界线是「有没有装好」：左栏是成功过的，右栏是所有还没成功的（失败、取消、
 * 进行中）。右栏给重试按钮，左栏不给 —— 一条已经通过 sha256 的模型再下一遍没有意义。
 */
import type { LibraryEntry } from './libraryEntry';
import { inferQuantization, modelFileName, sizeLabel } from './libraryEntry';
import { STATE_LABEL } from './protocol';

export interface ModelLibraryProps {
  readonly library: readonly LibraryEntry[];
  /** 有传输在跑时禁止重试：宿主一次只接受一个下载任务。 */
  readonly busy: boolean;
  readonly onRetry: (entry: LibraryEntry) => Promise<void>;
}

export function ModelLibrary({ library, busy, onRetry }: ModelLibraryProps) {
  const installed = library.filter((entry) => entry.state === 'succeeded');
  const available = library.filter((entry) => entry.state !== 'succeeded');

  return (
    <div className="model-library" data-testid="model-library">
      <section className="model-library__column" data-testid="model-library-installed">
        <h3>已安装（本次会话）</h3>
        <p className="model-library__hint">
          下载完成并通过 sha256 校验的模型。这里列的是这次会话里真实发生过的下载，
          不是宿主扫描磁盘的结果 —— 宿主没有列目录的命令，所以面板不假装知道盘上还有什么。
        </p>
        {installed.length === 0 ? (
          <p className="hint" data-testid="model-library-installed-empty">
            本次会话还没有装成功的模型。空 ≠ 读取失败：这一栏只记录本会话真实发生过的下载，
            不扫描磁盘 —— 盘上就算已经有模型，也不该在这里凭空出现。
          </p>
        ) : (
          <ul className="model-library__list">
            {installed.map((entry, index) => (
              <LibraryItem key={entry.id} entry={entry} index={index} column="installed" />
            ))}
          </ul>
        )}
      </section>

      <section className="model-library__column" data-testid="model-library-available">
        <h3>可下载 / 待完成</h3>
        <p className="model-library__hint">
          已经开始过、但还没装好的模型：失败与取消的都留在这里，可以从这一条重试。
          量化是从文件名推断的，推不出就写「未标注」。
        </p>
        {available.length === 0 ? (
          <p className="hint" data-testid="model-library-available-empty">
            本次会话没有待完成的下载。空 ≠ 读取失败：宿主没有「列出模型」的命令，
            这里只列本会话开始过的下载。
          </p>
        ) : (
          <ul className="model-library__list">
            {available.map((entry, index) => (
              <LibraryItem
                key={entry.id}
                entry={entry}
                index={index}
                column="available"
                onRetry={busy ? undefined : onRetry}
              />
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

/**
 * 模型库里的一条。
 *
 * 名字、大小、量化、状态四行分开写 testid，是为了让「这一条是什么」和「它到哪一步了」
 * 在测试与界面上都能被单独引用 —— 一个拼在一起的字符串两件事都读不出来。
 */
function LibraryItem({
  entry,
  index,
  column,
  onRetry,
}: {
  readonly entry: LibraryEntry;
  readonly index: number;
  readonly column: 'installed' | 'available';
  readonly onRetry?: (entry: LibraryEntry) => Promise<void>;
}) {
  const name = modelFileName(entry);
  const quant = inferQuantization(name);
  const statusClass =
    entry.state === 'succeeded'
      ? 'model-library__status model-library__status--done'
      : entry.state === 'failed'
        ? 'model-library__status model-library__status--failed'
        : 'model-library__status';

  return (
    <li className="model-library__item" data-testid={`model-library-${column}-${index}`}>
      <p
        className="model-library__name"
        data-testid={`model-library-${column}-${index}-name`}
        title={name}
      >
        {name}
      </p>
      <p className="model-library__meta" data-testid={`model-library-${column}-${index}-size`}>
        {sizeLabel(entry.expectedSize)}
      </p>
      <p className="model-library__meta" data-testid={`model-library-${column}-${index}-quant`}>
        量化 {quant ?? '未标注'}
        {quant === null ? '（文件名里没有量化标记）' : '（由文件名推断）'}
      </p>
      <p className={statusClass} data-testid={`model-library-${column}-${index}-status`}>
        {STATE_LABEL[entry.state]}
        {entry.failureCode === null ? '' : `（${entry.failureCode}）`}
      </p>
      {/* 条目上的落盘路径只在宿主报告过时才有；没有就是「还不知道」，不是空字符串。 */}
      <p
        className="model-library__meta model-library__path"
        data-testid={`model-library-${column}-${index}-path`}
        title={entry.targetPath ?? undefined}
      >
        {entry.targetPath === null ? '落盘路径：本次还没有报告' : `落盘路径：${entry.targetPath}`}
      </p>
      {column === 'available' && onRetry !== undefined ? (
        <div className="model-library__actions">
          <button
            type="button"
            className="button button--quiet"
            data-testid={`model-library-retry-${index}`}
            onClick={() => {
              void onRetry(entry);
            }}
          >
            重试这一条
          </button>
        </div>
      ) : null}
    </li>
  );
}
