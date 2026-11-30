/**
 * 诊断面板的失败文案（JOB-0030）。
 *
 * 面板有两个独立的失败面，它们绝不能共用一个
 * 说法：失败的*读取*意味着面板什么也显示不了，而失败的
 * *导出*意味着面板没问题，只是写入被拒了。两者都
 * 映射到 `ProjectionFailure`，好让既有的五状态卡片
 * （`pages/panelStates.tsx`）无需第二套词汇就能渲染它们。
 *
 * `app_api::diagnostics::export_diagnostics` 的每次拒绝都是一个
 * `INVALID_ARGUMENT`，携带七个已冻结 reason code 之一，位于
 * `details.reason`；选定文案的是那个 code——不是英文消息。
 * 任何认不出的都会落到共享投影目录，所以一个
 * `INTERNAL` 写错误仍会得到普通的重试说法。
 */
import { ErrorCode } from '@worldcreation/contracts';

import { readReason } from '../narrative/errors';
import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { DiagnosticsDecodeError } from './client';

/** `diagnostics.enabled = false`：没有写入任何内容，将来也不会写入任何内容。 */
export const REASON_DIAGNOSTICS_DISABLED = 'diagnostics-disabled';
/** * 目标已存在；包格式从不覆盖。 */
export const REASON_DESTINATION_EXISTS = 'destination-exists';

/** * 本模块能直接看到的两种 client 侧失败。 */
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
 * 把失败的 `diagnostics_report` 读取映射为面板文案。
 *
 * `read` 是纯进程内快照，所以这里没有“找不到世界”的
 * 说法：唯一有意思的结果只有解码不匹配，以及共享目录
 * 本来就解释过的那些。
 */
export function explainDiagnosticsError(value: unknown): ProjectionFailure {
  if (value instanceof DiagnosticsDecodeError) {
    return decodeFailure(value);
  }
  return explainProjectionError(value);
}

/**
 * 把失败的 `export_diagnostics` 写入映射为按钮文案。
 *
 * 每个 reason code 都有自己的恢复句子，因为它们要求
 * 真正不同的动作：把开关打回去、换一个
 * 目标路径，或者修掉磁盘上的权限/布局问题。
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