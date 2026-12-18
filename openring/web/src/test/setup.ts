import '@testing-library/jest-dom/vitest';
import { afterEach } from 'vitest';
import { cleanup } from '@testing-library/react';

// Times in the tests read as UTC wherever they run.
(globalThis as unknown as { process: { env: Record<string, string> } }).process.env.TZ = 'UTC';

afterEach(() => cleanup());
