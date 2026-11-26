import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App';
import { initTheme } from './theme';
import './styles.css';

/**
 * 首帧之前把主题落到 `<html data-theme>` 上。
 *
 * 必须在 `createRoot().render()` 之前调用：放到 React 的 effect 里做，暗色用户会先
 * 看到一帧亮色底再跳成黑色（闪白）。这里同步读一次 localStorage 与系统偏好，
 * 只写一个属性，不做别的事。
 */
initTheme();

const container = document.getElementById('root');
if (!container) {
  throw new Error('index.html is missing the #root element');
}

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
