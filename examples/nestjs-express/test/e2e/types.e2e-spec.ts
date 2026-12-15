/**
 * Type verification tests for generated AppRouter types.
 *
 * These tests verify that the Rust CLI generates valid TypeScript types
 * that can be imported and type-checked. If TypeScript compilation succeeds,
 * the generated types are valid.
 */
import type { AppRouter } from '../../src/@generated/server';

describe('Generated Types (e2e)', () => {
  it('AppRouter type is importable', () => {
    const routerType: AppRouter | null = null;
    expect(routerType).toBeNull();
  });

  it('AppRouter has expected router structure', () => {
    type UsersRouter = AppRouter['users'];
    type GetUserById = UsersRouter['getUserById'];

    expect(true).toBe(true);
  });

  it('AppRouter types nested procedures at each mounted path', () => {
    type Accounts = AppRouter['admin']['accounts']['list'];
    type SupportAccounts = AppRouter['admin']['support']['accounts']['list'];
    type Rename = AppRouter['admin']['accounts']['archived']['rename'];
    type RenameInput = Rename['_def']['$types']['input'];

    const input: RenameInput = { name: 'Ada' };
    expect(input.name).toBe('Ada');
    type Output = Accounts['_def']['$types']['output'];

    const output: Output = { name: 'Ada', calls: 1, middlewares: [] };
    const support: SupportAccounts | null = null;
    expect(output.calls).toBe(1);
    expect(support).toBeNull();
  });
});
