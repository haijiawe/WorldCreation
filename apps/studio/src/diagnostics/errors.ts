/**
 * Failure copy for the diagnostics panel (JOB-0030).
 *
 * The panel has two independent failure surfaces and they must not share a
 * story: a failed *read* means the panel cannot show anything, while a failed
 * *export* means the panel is fine and only the write was refused. Both are
 * mapped to `ProjectionFailure` so the existing five-state cards
 * (`pages/panelStates.tsx`) can render them without a second vocabulary.
 *
 * Every refusal from `app_api::diagnostics::export_diagnostics` is an
 * `INVALID_ARGUMENT` carrying one of the seven frozen reason codes in
 * `details.reason`; that code — not the English message — selects the copy.
 * Anything unrecognised falls through to the shared projection catalog, so an
 * `INTERNAL` write error still gets the ordinary retry story.
 */
import { ErrorCode } from '@worldcreation/contracts';

import { readReason } from '../narrative/errors';
import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { DiagnosticsDecodeError } from './client';

/** `diagnostics.enabled = false`: nothing was written and nothing will be. */
export const REASON_DIAGNOSTICS_DISABLED = 'diagnostics-disabled';
/** The destination already exists; the package format never overwrites. */
export const REASON_DESTINATION_EXISTS = 'destination-exists';

/** The two client-side failures this module can see directly. */
function decodeFailure(value: DiagnosticsDecodeError): ProjectionFailure {
  return {
    kind: 'not_retryable',
    code: ErrorCode.Internal,
    detail: value.message,
    title: '诊断数据无法解析',
    explanation:
      '宿主返回的诊断快照与冻结的 wire 形状不一致（字段缺失、类型错误，或计数不是十进制字符串）。面板不会猜测字段含义，也不会用 0 冒充缺失的读数。',
    recovery:
      '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端 DTO 对齐。',
    retryable: false,
    correlationId: '',
  };
}

function messageOf(value: unknown): string {
  if (value instanceof Error) {
    return value.message;
  }
  if (typeof value === 'string') {
    return value;
  }
  if (typeof value === 'object' && value !== null) {
    const message = (value as Record<string, unknown>)['message'];
    if (typeof message === 'string') {
      return message;
    }
  }
  return '';
}

function correlationOf(value: unknown): string {
  if (typeof value === 'object' && value !== null) {
    const correlationId = (value as Record<string, unknown>)['correlation_id'];
    if (typeof correlationId === 'string') {
      return correlationId;
    }
  }
  return '';
}

/**
 * Maps a failed `diagnostics_report` read to panel copy.
 *
 * `read` is a pure in-process snapshot, so there is no "world not found" story
 * here: the only interesting outcomes are a decode mismatch and whatever the
 * shared catalog already explains.
 */
export function explainDiagnosticsError(value: unknown): ProjectionFailure {
  if (value instanceof DiagnosticsDecodeError) {
    return decodeFailure(value);
  }
  return explainProjectionError(value);
}

/**
 * Maps a failed `export_diagnostics` write to button copy.
 *
 * Each reason code gets its own recovery sentence, because they call for
 * genuinely different actions: turning the switch back on, choosing another
 * destination, or fixing a permissions/layout problem on disk.
 */
export function explainDiagnosticsExportError(value: unknown): ProjectionFailure {
  if (value instanceof DiagnosticsDecodeError) {
    return decodeFailure(value);
  }

  const reason = readReason(value);

  if (reason === REASON_DIAGNOSTICS_DISABLED) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '诊断已关闭（diagnostics-disabled）',
      explanation:
        '`diagnostics.enabled` 现在是关闭状态：计数器不再累加，导出也会被拒绝，因此没有写出任何文件。这是用户可切换的开关，不是故障。',
      recovery:
        '如果想要诊断包，请把开关打开（宿主环境变量 WORLDCREATION_DIAGNOSTICS=1 或界面开关）后再导出；关闭状态下重试不会成功。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  if (reason === REASON_DESTINATION_EXISTS) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '目标诊断包已存在（destination-exists）',
      explanation:
        '导出目标路径上已经有一个同名目录。诊断包格式从不覆盖既有包，以免把上一份现场证据写没；因此这次没有写入任何内容。',
      recovery: '再点一次「导出诊断包」会使用新的 correlation id 生成新路径；若仍冲突，请清理旧包后重试。',
      retryable: true,
      correlationId: correlationOf(value),
    };
  }

  if (reason === 'not-a-directory') {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '导出目标不在目录内（not-a-directory）',
      explanation:
        '导出的父路径不存在，或者不是目录。诊断包只会写进宿主自己的数据目录，因此这通常意味着数据目录被删除或改名了。',
      recovery: '确认数据目录存在且可写后重试；不要用诊断面板去创建目录。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  if (reason === 'path-escape' || reason === 'symlink' || reason === 'case-collision') {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: `导出路径被拒绝（${reason}）`,
      explanation:
        '包内路径没有通过既有的落盘路径安全规则：必须是相对路径、不能穿出目标目录、不能是符号链接、也不能出现只有大小写不同的重名文件。这条规则与 `.wcexport` 共用。',
      recovery: '这是路径构造缺陷，重试不会改变结果。请记录 correlation id 并报告。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  if (reason === 'too-large') {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '诊断包超过体积上限（too-large）',
      explanation:
        '单个文件或整个包超过了既有的落盘上限（单文件 512 MiB、整包 2 GiB）。诊断数据本不该接近该量级，因此这通常意味着传入内容异常。',
      recovery: '原样重试不会成功；请记录 correlation id 并报告。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  return explainProjectionError(value);
}