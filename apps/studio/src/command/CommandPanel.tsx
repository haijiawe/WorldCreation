/**
 * 玩家命令面板（R31）：把三条命令做成一个表单，并如实显示裁决。
 *
 * # 为什么它和推进控件分开放
 *
 * 命令只排队，推进才让世界动。把两者混成一个按钮会让"已接受"看起来像
 * "已生效"——而这正是命令管道最容易骗人的地方。所以这里只提交，结果里
 * 明说下一次推进才落地。
 *
 * # 为什么命令 ID 在面板里保留
 *
 * 一次提交失败（网络、宿主拒绝）之后用户会再点一次；沿用同一个 ID，宿主
 * 才能把第二次点击识别成同一条命令的重试，而不是第二条命令。
 */
import { useMemo, useState } from 'react';

import {
  BEING_INTENTS,
  COMMAND_KINDS,
  MAX_TAX_BP,
  createTauriPlayerCommandClient,
  type CommandKind,
  type PlayerCommandClient,
  type PlayerCommandRequest,
  type PlayerCommandResult,
} from './client';
import './command.css';

const KIND_LABELS: Record<CommandKind, string> = {
  set_market_tax: '设定市场税率',
  treasury_grant: '国库拨款',
  order_being: '下达人物指令',
};

type Outcome =
  | { kind: 'idle' }
  | { kind: 'busy' }
  | { kind: 'done'; result: PlayerCommandResult }
  | { kind: 'failed'; message: string };

const IDLE: Outcome = { kind: 'idle' };

/** 一个仅在本次页面里唯一的幂等键；不需要密码学强度。 */
function newCommandId(): string {
  return `ui-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

/** 非负整数字符串，或 `null`。拒绝空串、负号与小数。 */
function parseWhole(text: string): number | null {
  const trimmed = text.trim();
  if (!/^(0|[1-9][0-9]*)$/.test(trimmed)) {
    return null;
  }
  const value = Number(trimmed);
  return Number.isSafeInteger(value) ? value : null;
}

export interface CommandPanelProps {
  /** 注入的传输；缺省是 Tauri 客户端。 */
  readonly client?: PlayerCommandClient;
  /** 命令的目标世界。`null` 会禁用提交而不是去猜。 */
  readonly worldId: string | null;
}

export function CommandPanel({ client, worldId }: CommandPanelProps) {
  const api = useMemo(() => client ?? createTauriPlayerCommandClient(), [client]);
  const [kind, setKind] = useState<CommandKind>('set_market_tax');
  const [location, setLocation] = useState('');
  const [taxBp, setTaxBp] = useState('800');
  const [being, setBeing] = useState('');
  const [amount, setAmount] = useState('100');
  const [intent, setIntent] = useState('forage');
  const [commandId, setCommandId] = useState(newCommandId);
  const [outcome, setOutcome] = useState<Outcome>(IDLE);

  const busy = outcome.kind === 'busy';

  const localFailure = (message: string) => {
    setOutcome({ kind: 'failed', message });
  };

  const submit = async () => {
    if (busy || worldId === null) {
      return;
    }
    const base: PlayerCommandRequest = {
      world_id: worldId,
      command_id: commandId,
      kind,
    };
    let request: PlayerCommandRequest;
    if (kind === 'set_market_tax') {
      const rate = parseWhole(taxBp);
      if (rate === null || rate > MAX_TAX_BP) {
        localFailure(`税率必须是 0 到 ${MAX_TAX_BP} 之间的整数（万分比）。`);
        return;
      }
      if (location.trim() === '') {
        localFailure('请填写市场地点 ID。');
        return;
      }
      request = { ...base, location: location.trim(), tax_bp: rate };
    } else if (kind === 'treasury_grant') {
      const value = parseWhole(amount);
      if (value === null || value < 1) {
        localFailure('拨款金额必须是正整数。');
        return;
      }
      if (being.trim() === '') {
        localFailure('请填写收款人物 ID。');
        return;
      }
      request = { ...base, being: being.trim(), amount: value };
    } else {
      if (being.trim() === '') {
        localFailure('请填写目标人物 ID。');
        return;
      }
      request = { ...base, being: being.trim(), intent };
    }

    setOutcome({ kind: 'busy' });
    try {
      const result = await api.submit(request);
      setOutcome({ kind: 'done', result });
    } catch (error) {
      localFailure(error instanceof Error ? error.message : String(error));
    }
  };

  const startOver = () => {
    setCommandId(newCommandId());
    setOutcome(IDLE);
  };

  return (
    <section className="panel" data-testid="panel-command">
      <h2>玩家命令</h2>
      <p className="panel__note">
        向当前世界提交一条命令。驱动它的是 <code>player_command</code>：命令只排队，
        <strong>下一次推进</strong>才写进世界。
      </p>

      <div className="command__form">
        <label className="command__field">
          <span>命令</span>
          <select
            value={kind}
            data-testid="command-kind"
            onChange={(event) => {
              setKind(event.target.value as CommandKind);
              setOutcome(IDLE);
            }}
          >
            {COMMAND_KINDS.map((value) => (
              <option key={value} value={value}>
                {KIND_LABELS[value]}
              </option>
            ))}
          </select>
        </label>

        {kind === 'set_market_tax' && (
          <>
            <label className="command__field">
              <span>地点 ID</span>
              <input
                value={location}
                data-testid="command-location"
                placeholder="市场的所在地点"
                onChange={(event) => setLocation(event.target.value)}
              />
            </label>
            <label className="command__field">
              <span>税率（万分比）</span>
              <input
                value={taxBp}
                data-testid="command-tax-bp"
                onChange={(event) => setTaxBp(event.target.value)}
              />
            </label>
          </>
        )}

        {kind === 'treasury_grant' && (
          <>
            <label className="command__field">
              <span>收款人物 ID</span>
              <input
                value={being}
                data-testid="command-being"
                onChange={(event) => setBeing(event.target.value)}
              />
            </label>
            <label className="command__field">
              <span>金额</span>
              <input
                value={amount}
                data-testid="command-amount"
                onChange={(event) => setAmount(event.target.value)}
              />
            </label>
          </>
        )}

        {kind === 'order_being' && (
          <>
            <label className="command__field">
              <span>目标人物 ID</span>
              <input
                value={being}
                data-testid="command-being"
                onChange={(event) => setBeing(event.target.value)}
              />
            </label>
            <label className="command__field">
              <span>意图</span>
              <select
                value={intent}
                data-testid="command-intent"
                onChange={(event) => setIntent(event.target.value)}
              >
                {BEING_INTENTS.map((value) => (
                  <option key={value} value={value}>
                    {value}
                  </option>
                ))}
              </select>
            </label>
          </>
        )}

        <div className="command__actions">
          <button
            type="button"
            className="button"
            data-testid="command-submit"
            disabled={busy || worldId === null}
            onClick={() => {
              void submit();
            }}
          >
            提交命令
          </button>
          <button type="button" className="button" data-testid="command-reset" onClick={startOver}>
            换一条新命令
          </button>
        </div>
        <p className="hint" data-testid="command-id">
          幂等键 {commandId}
        </p>
      </div>

      {outcome.kind === 'failed' && (
        <p className="command__failed" data-testid="command-failed" role="alert">
          {outcome.message}
        </p>
      )}

      {outcome.kind === 'done' && (
        <div
          className={outcome.result.accepted ? 'command__ok' : 'command__refused'}
          data-testid="command-result"
        >
          <strong>
            {outcome.result.accepted
              ? '已接受（ACCEPTED）'
              : `被拒绝（${outcome.result.code}）`}
          </strong>
          <p>
            {outcome.result.accepted
              ? '命令已排队：下一次推进才写进世界，之后可在状态视图里核对。'
              : outcome.result.detail}
          </p>
          <p className="hint">
            tick {outcome.result.tick} · 版本 {outcome.result.revision} · 已接受{' '}
            {outcome.result.commands_applied} / 已拒绝 {outcome.result.commands_rejected}
          </p>
        </div>
      )}
    </section>
  );
}
