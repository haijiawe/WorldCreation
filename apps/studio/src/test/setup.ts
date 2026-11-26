import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

// Testing Library auto-cleans only when Vitest globals are enabled; this project
// imports explicitly, so the unmount has to be registered by hand.
afterEach(() => {
  cleanup();
});