import { Test } from '@nestjs/testing';
import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import request from 'supertest';

describe('nested provider mounts', () => {
  const project = mkdtempSync(join(__dirname, '.nested-'));
  const cli = join(
    dirname(require.resolve('nestjs-trpc')),
    '../bin/nestjs-trpc.js',
  );

  beforeAll(() => {
    cpSync(join(__dirname, 'nested'), project, { recursive: true });
  });

  afterAll(() => rmSync(project, { recursive: true, force: true }));

  it('keeps HTTP and generated types in sync as parents are removed', async () => {
    for (const stage of ['both-mounts', 'one-mount', 'no-parents']) {
      const parentsRegistered = stage !== 'no-parents';
      const supportMount = stage === 'both-mounts';
      const entrypoint = `app-${stage}.module.ts`;
      writeFileSync(
        join(project, entrypoint),
        `
        import { Module } from '@nestjs/common';
        import { Query, Router, TRPCModule } from 'nestjs-trpc';
        import { UsersProcedures } from './index';
        import { UsersModule } from './users.module';
        import { AdminRouter } from './admin.router';
        @Router({ alias: 'support', nested: { ${supportMount ? "staff: { 'user-list': UsersProcedures }" : ''} } })
        class SupportRouter {
          @Query() status() { return 'ready'; }
        }
        @Module({ imports: [TRPCModule.forRoot({}), UsersModule], providers: [${parentsRegistered ? 'AdminRouter, SupportRouter' : ''}] })
        export class AppModule {}
      `,
      );
      execFileSync(
        process.execPath,
        [cli, 'generate', '--entrypoint', entrypoint, '--output', 'server.ts'],
        { cwd: project },
      );

      writeFileSync(
        join(project, 'client.ts'),
        `
        import type { inferRouterInputs, inferRouterOutputs } from '@trpc/server';
        import type { AppRouter } from './server';
        type Inputs = inferRouterInputs<AppRouter>;
        declare const output: inferRouterOutputs<AppRouter>;
        const plan: 'paid' = output.paid.plan;
        const tier: Inputs['paid']['plan'] = 'pro';
        // @ts-expect-error Each provider has its own input schema.
        const wrongTier: typeof tier = { id: 1 };
        // @ts-expect-error An ordinary provider has no independent route.
        output.usersProcedures;
        ${
          parentsRegistered
            ? `
          output.support.status;
          const input: Inputs['admin']['users']['list'] = { id: 1 };
          // @ts-expect-error The provider input requires a numeric id.
          const wrong: typeof input = { id: '1' };
          const id: number = output.admin.users.list[0].id;
          // @ts-expect-error Inferred return type comes from UsersProcedures.list.
          const wrongId: string = output.admin.users.list[0].id;
          const nestedPlan: string = output.admin.users.paid.plan;
          // @ts-expect-error Only decorated methods are exposed.
          output.admin.users.helper;
        `
            : '// @ts-expect-error AdminRouter was removed.\noutput.admin;'
        }
        ${
          supportMount
            ? "const id2: number = output.support.staff['user-list'].list[0].id;"
            : parentsRegistered
              ? '// @ts-expect-error The staff mount was removed.\noutput.support.staff;'
              : '// @ts-expect-error SupportRouter was removed.\noutput.support;'
        }
      `,
      );
      execFileSync(
        process.execPath,
        [
          require.resolve('typescript/bin/tsc'),
          '--noEmit',
          '--strict',
          '--skipLibCheck',
          '--target',
          'ES2021',
          '--module',
          'commonjs',
          '--experimentalDecorators',
          '--emitDecoratorMetadata',
          'client.ts',
        ],
        { cwd: project, stdio: 'inherit' },
      );

      const module = await Test.createTestingModule({
        imports: [require(join(project, entrypoint)).AppModule],
      }).compile();
      const app = module.createNestApplication();
      try {
        await app.init();
        const http = request(app.getHttpServer());
        let calls = 0;
        for (const [path, mounted] of [
          ['admin.users.list', parentsRegistered],
          ['support.staff.user-list.list', supportMount],
        ] as const) {
          const response = await http
            .get('/trpc/' + path)
            .query({ input: JSON.stringify({ id: 7 }) })
            .expect(mounted ? 200 : 404);
          if (mounted) {
            expect(response.body.result.data).toEqual([
              { id: 7, call: ++calls },
            ]);
          }
        }
        const nestedPlan = await http
          .get('/trpc/admin.users.paid.plan')
          .expect(parentsRegistered ? 200 : 404);
        if (parentsRegistered) expect(nestedPlan.body.result.data).toBe('paid');
        await http
          .get('/trpc/support.status')
          .expect(parentsRegistered ? 200 : 404);
        await http.get('/trpc/usersProcedures.list').expect(404);
        await http.get('/trpc/admin.users.helper').expect(404);
        const plan = await http.get('/trpc/paid.plan').expect(200);
        expect(plan.body.result.data).toBe('paid');
      } finally {
        await app.close();
      }
    }
  }, 60000);
});
