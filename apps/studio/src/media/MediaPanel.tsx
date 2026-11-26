/**
 * 媒体面板（CAP-096）：生成一张图或一段语音，并如实说明它是什么、在哪。
 *
 * # 为什么先读状态再画按钮
 *
 * 生成一次图像要等几十秒、要花钱；端点没配密钥时，点下去只会换来一条
 * `media_provider_not_configured`。所以面板挂载时先调 `media_status`（只做配置检查，不碰
 * 网络），端点没配就**把按钮写成「未配置」并禁用**，而不是画一个看起来能用的按钮。这条
 * 判断在界面上必须看得见：按钮文字就是它。
 *
 * # 为什么不显示预览图
 *
 * 宿主还没有为 `worldmedia://` 注册协议处理器（`tauri::Builder` 里没有
 * `register_uri_scheme_protocol`），所以 webview **加载不了**这个地址。画一个 `<img
 * src="worldmedia://...">` 只会得到一个破图，那等于用界面骗人。这里因此只显示地址、字节数
 * 与两个摘要，并给出「复制 URL」——地址本身是真的，能被宿主侧的工具或脚本使用。
 *
 * # 四个诚实的结果状态
 *
 * idle / busy / done / failed 各自有独立渲染：失败会带 `ErrorCode` 与 `details.reason`，
 * 由 `explainMediaError` 翻成人话。同一份产物（同一段提示词、同一组参数）第二次生成会命中
 * 磁盘，面板照实显示同样的摘要——摘要相同这件事本身就是「没有重复花钱」的证据。
 */
import { useEffect, useState } from 'react';

import { FailureCard } from '../pages/panelStates';
import { Badge } from '../theme';

import {
  IMAGE_SIZE_SUGGESTIONS,
  SPEED_MILLI_MAX,
  SPEED_MILLI_MIN,
  approxByteSize,
  explainMediaError,
  type MediaAssetDto,
  type MediaClient,
  type MediaFailure,
  type MediaKind,
  type MediaStatusDto,
} from './client';
import './media.css';

/** 状态读取：三态，且「读不出来」绝不折叠成「未配置」。 */
type StatusView =
  | { kind: 'loading' }
  | { kind: 'ready'; status: MediaStatusDto }
  | { kind: 'failed'; failure: MediaFailure };

/** 一次生成的结果。 */
type Outcome =
  | { kind: 'idle' }
  | { kind: 'busy' }
  | { kind: 'done'; asset: MediaAssetDto }
  | { kind: 'failed'; failure: MediaFailure };

const IDLE: Outcome = { kind: 'idle' };

/** 复制按钮的三种可见结果：复制了、要手动复制、还没按。 */
type CopyState = 'idle' | 'copied' | 'manual';

export interface MediaPanelProps {
  /** 注入的传输；生产用 Tauri 实现，测试用桩。 */
  readonly client: MediaClient;
  /** 产物落在哪个世界目录下。`null` 时按钮禁用，而不是猜一个世界。 */
  readonly worldId: string | null;
}

export function MediaPanel({ client, worldId }: MediaPanelProps) {
  const [statusView, setStatusView] = useState<StatusView>({ kind: 'loading' });
  const [statusAttempt, setStatusAttempt] = useState(0);

  const [imagePrompt, setImagePrompt] = useState('');
  const [imageSize, setImageSize] = useState(IMAGE_SIZE_SUGGESTIONS[0] ?? '1024x1024');
  const [speechText, setSpeechText] = useState('');
  const [speechVoice, setSpeechVoice] = useState('');
  const [speechSpeed, setSpeechSpeed] = useState('');

  const [busyKind, setBusyKind] = useState<MediaKind | null>(null);
  const [outcomes, setOutcomes] = useState<Record<MediaKind, Outcome>>({
    image: IDLE,
    speech: IDLE,
  });

  useEffect(() => {
    let cancelled = false;
    setStatusView({ kind: 'loading' });

    client.status().then(
      (status) => {
        if (!cancelled) {
          setStatusView({ kind: 'ready', status });
        }
      },
      (error: unknown) => {
        if (!cancelled) {
          setStatusView({ kind: 'failed', failure: explainMediaError(error) });
        }
      },
    );

    return () => {
      cancelled = true;
    };
  }, [client, statusAttempt]);

  const ready = statusView.kind === 'ready' && statusView.status.ready;
  const busy = busyKind !== null;

  /**
   * 按钮文字就是状态。
   *
   * 「读取状态中…」与「状态未知」不是「未配置」：前者还没读完，后者读失败了。把三者写成同一个
   * 词，就等于在不知道的时候断言了确定的事。
   */
  const label = ready
    ? null
    : statusView.kind === 'loading'
      ? '读取状态中…'
      : statusView.kind === 'failed'
        ? '状态未知'
        : '未配置';

  const setOutcome = (kind: MediaKind, outcome: Outcome) => {
    setOutcomes((previous) => ({ ...previous, [kind]: outcome }));
  };

  const run = async (kind: MediaKind) => {
    if (worldId === null || busy || !ready) {
      return;
    }
    setBusyKind(kind);
    setOutcome(kind, { kind: 'busy' });
    try {
      const asset =
        kind === 'image'
          ? await client.generate({ worldId, kind, prompt: imagePrompt, size: imageSize })
          : await client.generate({
              worldId,
              kind,
              prompt: speechText,
              voice: speechVoice,
              speedMilli: speedValue(speechSpeed),
            });
      setOutcome(kind, { kind: 'done', asset });
    } catch (error) {
      setOutcome(kind, { kind: 'failed', failure: explainMediaError(error) });
    } finally {
      setBusyKind(null);
    }
  };

  const statusBadgeVariant = ready ? 'ok' : statusView.kind === 'failed' ? 'warn' : 'quiet';
  const statusBadgeText = ready
    ? '端点已配置'
    : statusView.kind === 'loading'
      ? '正在读取状态'
      : statusView.kind === 'failed'
        ? '状态读取失败'
        : '未配置';

  return (
    <section className="panel media" data-testid="panel-media">
      <header className="media__head">
        <h2>媒体生成</h2>
        <Badge
          variant={statusBadgeVariant}
          mono={false}
          testId="media-status-badge"
          title="这是一次配置检查（读环境里的端点地址与密钥），不是对端点的网络探测。"
        >
          {statusBadgeText}
        </Badge>
      </header>

      <p className="panel__note">
        图像与语音各生成一次，产物写进当前世界的数据目录（<code>media/</code>），同一段提示词
        与同一组参数只会生成一份：第二次调用命中磁盘，不再请求端点。
      </p>

      {statusView.kind === 'loading' ? (
        <p className="hint" data-testid="media-status-loading" aria-live="polite">
          正在读取媒体端点配置…
        </p>
      ) : null}

      {statusView.kind === 'ready' ? (
        <p className="hint" data-testid="media-status-detail">
          {statusView.status.detail}
          {statusView.status.provider !== null ? `（端点：${statusView.status.provider}）` : ''}
        </p>
      ) : null}

      {statusView.kind === 'ready' && !statusView.status.ready ? (
        <p className="hint media__blocked" data-testid="media-not-configured">
          端点没有配置，所以生成按钮显示「未配置」并且不可点击。这里不会用占位图假装生成成功：
          没有配置就是没有配置，改动提示词也换不来一次真实生成。
        </p>
      ) : null}

      {statusView.kind === 'failed' ? (
        <FailureCard
          panel="media-status"
          failure={statusView.failure}
          onReload={() => {
            setStatusAttempt((value) => value + 1);
          }}
        />
      ) : null}

      {worldId === null ? (
        <p className="hint" data-testid="media-no-world">
          还没有选中世界，生成按钮先禁用——它需要一个具体的 world id 才知道该把产物写到哪个目录。
        </p>
      ) : null}

      <div className="media__grid">
        <section className="media__block" data-testid="media-image-block">
          <h3>图像</h3>
          <p className="hint">提示词 + 尺寸。尺寸原样转给端点，这里不做猜测性的校验。</p>

          <label className="media__field">
            <span>提示词</span>
            <textarea
              data-testid="media-image-prompt"
              rows={3}
              value={imagePrompt}
              placeholder="例如：雨夜的霓虹街道，青灰色调，长焦压缩"
              onChange={(event) => {
                setImagePrompt(event.target.value);
              }}
            />
          </label>

          <label className="media__field">
            <span>尺寸</span>
            <input
              data-testid="media-image-size"
              type="text"
              list="media-image-sizes"
              value={imageSize}
              onChange={(event) => {
                setImageSize(event.target.value);
              }}
            />
            <datalist id="media-image-sizes">
              {IMAGE_SIZE_SUGGESTIONS.map((size) => (
                <option key={size} value={size} />
              ))}
            </datalist>
          </label>

          <button
            type="button"
            className="button"
            data-testid="media-image-generate"
            data-state={ready ? 'ready' : 'blocked'}
            disabled={!ready || busy || worldId === null}
            onClick={() => {
              void run('image');
            }}
          >
            {busyKind === 'image' ? '正在生成…' : (label ?? '生成图像')}
          </button>

          <OutcomeView
            kind="image"
            outcome={outcomes.image}
            testId="media-image"
            onRetry={() => {
              void run('image');
            }}
          />
        </section>

        <section className="media__block" data-testid="media-speech-block">
          <h3>语音</h3>
          <p className="hint">
            文本 + 音色 + 语速。语速是千分数（{SPEED_MILLI_MIN}–{SPEED_MILLI_MAX}），留空则用端点默认。
          </p>

          <label className="media__field">
            <span>文本</span>
            <textarea
              data-testid="media-speech-text"
              rows={3}
              value={speechText}
              placeholder="要朗读的句子，例如：天亮了，城门口的队伍还没有散。"
              onChange={(event) => {
                setSpeechText(event.target.value);
              }}
            />
          </label>

          <div className="media__row">
            <label className="media__field">
              <span>音色</span>
              <input
                data-testid="media-speech-voice"
                type="text"
                value={speechVoice}
                placeholder="留空用端点默认"
                onChange={(event) => {
                  setSpeechVoice(event.target.value);
                }}
              />
            </label>

            <label className="media__field">
              <span>语速（千分数）</span>
              <input
                data-testid="media-speech-speed"
                type="number"
                min={SPEED_MILLI_MIN}
                max={SPEED_MILLI_MAX}
                step={10}
                value={speechSpeed}
                placeholder="1000"
                onChange={(event) => {
                  setSpeechSpeed(event.target.value);
                }}
              />
            </label>
          </div>

          <button
            type="button"
            className="button"
            data-testid="media-speech-generate"
            data-state={ready ? 'ready' : 'blocked'}
            disabled={!ready || busy || worldId === null}
            onClick={() => {
              void run('speech');
            }}
          >
            {busyKind === 'speech' ? '正在生成…' : (label ?? '生成语音')}
          </button>

          <OutcomeView
            kind="speech"
            outcome={outcomes.speech}
            testId="media-speech"
            onRetry={() => {
              void run('speech');
            }}
          />
        </section>
      </div>
    </section>
  );
}

/** 「语速」输入框转成请求字段：留空是 null（用端点默认），否则原样交给 client 校验。 */
function speedValue(raw: string): number | null {
  const trimmed = raw.trim();
  if (trimmed === '') {
    return null;
  }
  return Number(trimmed);
}

/** 一块产物的结果渲染：idle 什么都不画，busy 一句话，done 一份结果，failed 一张失败卡。 */
function OutcomeView({
  kind,
  outcome,
  testId,
  onRetry,
}: {
  readonly kind: MediaKind;
  readonly outcome: Outcome;
  readonly testId: string;
  readonly onRetry: () => void;
}) {
  if (outcome.kind === 'idle') {
    return null;
  }

  if (outcome.kind === 'busy') {
    return (
      <p className="hint" data-testid={`${testId}-busy`} aria-live="polite">
        正在请求端点并落盘，最长等 {kind === 'image' ? '3 分钟' : '1 分钟'}…
      </p>
    );
  }

  if (outcome.kind === 'failed') {
    return <FailureCard panel={testId} failure={outcome.failure} onReload={onRetry} />;
  }

  return <ResultCard kind={kind} asset={outcome.asset} testId={testId} />;
}

/** 一份产物的身份：地址、字节、两个摘要，外加一个真的会写剪贴板的「复制 URL」。 */
function ResultCard({
  kind,
  asset,
  testId,
}: {
  readonly kind: MediaKind;
  readonly asset: MediaAssetDto;
  readonly testId: string;
}) {
  const [copy, setCopy] = useState<CopyState>('idle');
  const approx = approxByteSize(asset.bytes);

  const copyUrl = async () => {
    const clipboard = navigator.clipboard;
    if (!clipboard) {
      // 没有剪贴板就把地址留在页面上让人自己选中：不要假装复制成功。
      setCopy('manual');
      return;
    }
    try {
      await clipboard.writeText(asset.url);
      setCopy('copied');
    } catch {
      setCopy('manual');
    }
  };

  return (
    <div className="media__result" data-testid={`${testId}-result`} data-kind={kind}>
      <p className="media__result-head">
        <Badge variant="accent" mono={false}>
          {kind === 'image' ? '图像已就绪' : '语音已就绪'}
        </Badge>
        <code className="media__media-type" data-testid={`${testId}-media-type`}>
          {asset.media_type}
        </code>
      </p>

      <div className="media__url">
        <code className="media__url-value" data-testid={`${testId}-url`} title="产物地址（不含盘符）">
          {asset.url}
        </code>
        <button
          type="button"
          className="button button--ghost"
          data-testid={`${testId}-copy`}
          onClick={() => {
            void copyUrl();
          }}
        >
          复制 URL
        </button>
      </div>

      <p className="hint" data-testid={`${testId}-copy-state`} aria-live="polite">
        {copy === 'copied'
          ? '地址已复制到剪贴板。'
          : copy === 'manual'
            ? '这个 webview 不给剪贴板权限，请手动选中上面那行地址复制。'
            : '宿主没有为 worldmedia:// 注册协议处理器，所以这里不渲染预览；地址可以直接复制给宿主侧的工具或脚本。'}
      </p>

      <dl className="facts">
        <div className="facts__row">
          <dt>字节</dt>
          <dd data-testid={`${testId}-bytes`}>
            {asset.bytes}
            {approx !== null ? ` 字节（${approx}）` : ' 字节'}
          </dd>
        </div>
        <div className="facts__row">
          <dt>请求摘要</dt>
          <dd>
            <code data-testid={`${testId}-request-digest`} title="同一段提示词 + 同一组参数 → 同一份产物">
              {asset.request_digest}
            </code>
          </dd>
        </div>
        <div className="facts__row">
          <dt>内容摘要</dt>
          <dd>
            <code data-testid={`${testId}-content-digest`} title="落盘字节的 sha256">
              {asset.content_digest}
            </code>
          </dd>
        </div>
        <div className="facts__row">
          <dt>扩展名</dt>
          <dd data-testid={`${testId}-extension`}>{asset.extension}</dd>
        </div>
      </dl>
    </div>
  );
}
