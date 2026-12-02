/**
 * 自动更新 IPC 客户端。
 *
 * 端点由宿主环境变量 `WORLDCREATION_UPDATE_ENDPOINT` 决定，前端不拼 URL；
 * 签名公钥编译进 `tauri.conf.json`，私钥只在发布机。检查与安装分开，
 * 是因为安装会退出进程，前端只能把“安装器已启动”作为可见状态。
 */
import { invoke } from '@tauri-apps/api/core';

export const UPDATE_CHECK_COMMAND = 'update_check';
export const UPDATE_INSTALL_COMMAND = 'update_install';

export type UpdateState = 'unconfigured' | 'current' | 'available' | 'installing';

export interface UpdateCheckDto {
  state: UpdateState;
  currentVersion: string;
  version: string | null;
  notes: string | null;
  publishedAt: string | null;
  endpoint: string | null;
}

export async function checkForUpdate(): Promise<UpdateCheckDto> {
  return invoke<UpdateCheckDto>(UPDATE_CHECK_COMMAND);
}

export async function installUpdate(): Promise<UpdateCheckDto> {
  return invoke<UpdateCheckDto>(UPDATE_INSTALL_COMMAND);
}
