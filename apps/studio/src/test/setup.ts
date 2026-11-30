import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

// Testing Library 只在启用 Vitest 全局变量时自动清理；本项目
// 采用显式导入，所以卸载必须手动注册。
afterEach(() => {
  cleanup();
});