/**
 * 「从哪里下、期望拿到什么」—— 下载的**输入**这一职责。
 *
 * 这个文件只回答一件事：用户填的四个字段现在是什么、点「开始」会发生什么、现在能不能点。
 * 它不认识进度、不认识模型库、也不认识宿主的错误码 —— 那些都是别的文件的事。这样分开的
 * 好处很具体：一个「开始按钮为什么是灰的」的问题，只需要读这一个文件（和它拿到的那几个
 * 布尔），不必在一千行里翻找。
 *
 * 四个字段的语义与「为什么是手填而不是选文件」的理由，写在 `ModelDownloadPanel.tsx` 的
 * 文件头注释里（保持原样）。
 */
import type { ModelFormFields } from './validation';

export interface DownloadSourceFormProps {
  readonly fields: ModelFormFields;
  readonly setField: (name: keyof ModelFormFields, value: string) => void;
  readonly online: boolean;
  readonly busy: boolean;
  readonly onStart: () => void;
  readonly onCancel: () => void;
}

export function DownloadSourceForm({
  fields,
  setField,
  online,
  busy,
  onStart,
  onCancel,
}: DownloadSourceFormProps) {
  return (
    <>
      {online ? null : (
        <p className="model-offline" data-testid="model-download-offline">
          <strong>当前没有网络连接。</strong>
          浏览器的 <code>离线 / 在线</code>{' '}
          事件已经触发，所以「开始下载」是禁用的：现在按下它只会得到一个注定的传输失败。
          网络恢复后这条提示会自己消失，不需要刷新。已经写进 <code>.part</code> 的字节仍然在盘上，
          恢复后重新开始会从那里续传。
        </p>
      )}

      <div className="model-download__row">
        <label>
          模型地址（http / https）
          <input
            data-testid="model-download-url"
            value={fields.url}
            onChange={(event) => setField('url', event.target.value)}
            placeholder="https://example.invalid/models/qwen.gguf"
          />
        </label>
        <label>
          期望大小（字节）
          <input
            data-testid="model-download-size"
            inputMode="numeric"
            value={fields.sizeBytes}
            onChange={(event) => setField('sizeBytes', event.target.value)}
            placeholder="4294967296"
          />
        </label>
        <label>
          期望 sha256（64 位十六进制）
          <input
            data-testid="model-download-sha256"
            value={fields.sha256}
            onChange={(event) => setField('sha256', event.target.value)}
            placeholder={'0'.repeat(64)}
          />
        </label>
        <label>
          保存到（可空，留空由后端决定）
          <input
            data-testid="model-download-target"
            value={fields.targetPath}
            onChange={(event) => setField('targetPath', event.target.value)}
            placeholder="D:\\models\\qwen.gguf"
          />
        </label>
      </div>

      <div className="model-download__actions">
        <button
          type="button"
          data-testid="model-download-start"
          onClick={onStart}
          disabled={busy || !online}
        >
          {busy ? '正在下载…' : '开始下载'}
        </button>
        <button type="button" data-testid="model-download-cancel" onClick={onCancel} disabled={!busy}>
          取消下载
        </button>
      </div>

      {/* 取消是不可逆的「这一次传输结束了」，但它不删盘上的字节 —— 这一点必须写出来，
          否则用户会以为取消等于清空，从而不敢按。 */}
      <p className="hint" data-testid="model-download-cancel-note">
        取消只结束这一次传输：已经写进 <code>.part</code> 的字节会留在盘上，下次从断点续传。
        它不会删除任何已下载的内容，也不会删掉模型库里的这一条记录。
      </p>
    </>
  );
}
