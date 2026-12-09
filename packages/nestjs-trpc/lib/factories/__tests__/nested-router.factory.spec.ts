import type { NestedRouterMap } from '../../decorators/router.decorator';
import { Inject, Injectable, Module, Scope } from '@nestjs/common';
import type { ModuleMetadata } from '@nestjs/common';
import { MetadataScanner } from '@nestjs/core';
import { Test, TestingModule } from '@nestjs/testing';
import { initTRPC } from '@trpc/server';
import { z } from 'zod';
import {
  Ctx,
  Input,
  Path,
  Query,
  Router,
  UseMiddlewares,
} from '../../decorators';
import type { MiddlewareOptions } from '../../interfaces';
import { TRPC_LOGGER } from '../../trpc.constants';
import { ProcedureFactory } from '../procedure.factory';
import { RouterFactory } from '../router.factory';
import { TRPCFactory } from '../trpc.factory';

type TraceContext = { trace: string[] };
const t = initTRPC.context<TraceContext>().create();

@Injectable()
class UsersService {
  list(limit: number) {
    return `users:${limit}`;
  }
}

class AdminMiddleware {
  use({ ctx, next }: MiddlewareOptions<TraceContext>) {
    return next({ ctx: { trace: [...ctx.trace, 'admin'] } });
  }
}

class UsersMiddleware {
  use({ ctx, next }: MiddlewareOptions<TraceContext>) {
    return next({ ctx: { trace: [...ctx.trace, 'users'] } });
  }
}

@Injectable()
class ListMiddleware {
  constructor(private readonly users: UsersService) {}

  use({ ctx, next }: MiddlewareOptions<TraceContext>) {
    return next({ ctx: { trace: [...ctx.trace, this.users.list(0)] } });
  }
}

@Injectable()
@UseMiddlewares(UsersMiddleware)
class UsersProcedures {
  constructor(private readonly users: UsersService) {}

  @Query({ input: z.object({ limit: z.number() }) })
  @UseMiddlewares(ListMiddleware)
  list(
    @Input('limit') limit: number,
    @Ctx() ctx: TraceContext,
    @Path() path: string,
  ) {
    return { result: this.users.list(limit), trace: ctx.trace, path };
  }

  helper() {
    return 'private';
  }
}

class PaidProcedures {
  @Query()
  list(@Ctx() ctx: TraceContext) {
    return ctx.trace;
  }
}

@Router({ alias: 'accounts' })
class AccountProcedures {
  @Query()
  get() {
    return 'account';
  }
}

@Module({
  providers: [
    UsersService,
    UsersMiddleware,
    ListMiddleware,
    UsersProcedures,
    PaidProcedures,
    AccountProcedures,
    { provide: 'users-alias', useExisting: UsersProcedures },
    { provide: 'account-alias', useExisting: AccountProcedures },
  ],
  exports: [UsersProcedures],
})
class UsersModule {}

@Router({
  alias: 'Admin Panel',
  nested: {
    users: {
      procedures: UsersProcedures,
      nested: { 'paid-users': PaidProcedures },
    },
    staff: { current: UsersProcedures },
    account: AccountProcedures,
  },
})
@UseMiddlewares(AdminMiddleware)
class AdminRouter {}

@Router({ nested: { users: UsersProcedures } })
class PortalRouter {}

describe('Nested routers', () => {
  let module: TestingModule;
  const logger = { log: jest.fn() };

  async function createFactory({ imports, providers }: ModuleMetadata) {
    module = await Test.createTestingModule({
      imports,
      providers: [
        MetadataScanner,
        ProcedureFactory,
        RouterFactory,
        TRPCFactory,
        { provide: TRPC_LOGGER, useValue: logger },
        ...(providers ?? []),
      ],
    }).compile();
    return module.get(TRPCFactory);
  }

  async function createRouter(metadata: ModuleMetadata) {
    const factory = await createFactory(metadata);
    const procedure = t.procedure.use(({ next }) =>
      next({ ctx: { trace: ['global'] } }),
    );
    return factory.serializeAppRoutes(t.router, procedure);
  }

  afterEach(async () => {
    await module?.close();
  });

  it('mounts feature providers with private dependencies at each public path', async () => {
    const appRouter = await createRouter({
      imports: [UsersModule],
      providers: [
        AdminRouter,
        PortalRouter,
        AdminMiddleware,
        {
          provide: ListMiddleware,
          useValue: {
            use: () => {
              throw new Error('wrong module');
            },
          },
        },
      ],
    });
    const caller = appRouter.createCaller({ trace: [] }) as Record<string, any>;

    await expect(caller.adminPanel.users.list({ limit: 2 })).resolves.toEqual({
      result: 'users:2',
      trace: ['global', 'admin', 'users', 'users:0'],
      path: 'adminPanel.users.list',
    });
    await expect(caller.adminPanel.users['paid-users'].list()).resolves.toEqual(
      ['global', 'admin'],
    );
    await expect(
      caller.adminPanel.staff.current.list({ limit: 3 }),
    ).resolves.toMatchObject({
      result: 'users:3',
      path: 'adminPanel.staff.current.list',
    });
    await expect(caller.portalRouter.users.list({ limit: 4 })).resolves.toEqual(
      {
        result: 'users:4',
        trace: ['global', 'users', 'users:0'],
        path: 'portalRouter.users.list',
      },
    );
    await expect(caller.adminPanel.account.get()).resolves.toBe('account');
    await expect(caller.accounts.get()).resolves.toBe('account');
    expect(appRouter._def.procedures).not.toHaveProperty([
      'usersProcedures.list',
    ]);
    expect(appRouter._def.procedures).not.toHaveProperty([
      'adminPanel.users.helper',
    ]);
    expect(logger.log).toHaveBeenCalledWith(
      'Mapped {Query, adminPanel.users.list} route.',
      'Router Factory',
    );
  });

  it('removes mounted procedures when their parent is removed', async () => {
    const appRouter = await createRouter({ imports: [UsersModule] });

    expect(Object.keys(appRouter._def.procedures)).toEqual(['accounts.get']);
  });

  it('runs distinct middleware instances registered under the same token', async () => {
    @Router({ nested: { users: UsersProcedures } })
    @UseMiddlewares(UsersMiddleware)
    class RootRouter {}

    const appRouter = await createRouter({
      imports: [UsersModule],
      providers: [
        RootRouter,
        {
          provide: UsersMiddleware,
          useValue: {
            use: ({ ctx, next }: MiddlewareOptions<TraceContext>) =>
              next({ ctx: { trace: [...ctx.trace, 'root'] } }),
          },
        },
      ],
    });
    const caller = appRouter.createCaller({ trace: [] }) as Record<string, any>;

    await expect(caller.rootRouter.users.list({ limit: 5 })).resolves.toEqual({
      result: 'users:5',
      trace: ['global', 'root', 'users', 'users:0'],
      path: 'rootRouter.users.list',
    });
  });

  it('resolves middleware through imports and re-exports of each feature module', async () => {
    const traceTag = Symbol('traceTag');

    @Injectable()
    class TraceMiddleware {
      constructor(@Inject(traceTag) private readonly tag: string) {}

      use({ ctx, next }: MiddlewareOptions<TraceContext>) {
        return next({ ctx: { trace: [...ctx.trace, this.tag] } });
      }
    }

    @Module({
      providers: [TraceMiddleware, { provide: traceTag, useValue: 'users' }],
      exports: [TraceMiddleware],
    })
    class UsersTraceModule {}

    @Module({ imports: [UsersTraceModule], exports: [UsersTraceModule] })
    class SharedUsersTraceModule {}

    @Module({
      providers: [TraceMiddleware, { provide: traceTag, useValue: 'billing' }],
      exports: [TraceMiddleware],
    })
    class BillingTraceModule {}

    @Module({ imports: [BillingTraceModule] })
    class PrivateBillingTraceModule {}

    @UseMiddlewares(TraceMiddleware)
    class TracedUsers extends PaidProcedures {}

    @UseMiddlewares(TraceMiddleware)
    class TracedBilling extends PaidProcedures {}

    @Module({
      imports: [PrivateBillingTraceModule, SharedUsersTraceModule],
      providers: [TracedUsers],
    })
    class UsersFeatureModule {}

    @Module({ imports: [BillingTraceModule], providers: [TracedBilling] })
    class BillingFeatureModule {}

    @Router({ nested: { users: TracedUsers, billing: TracedBilling } })
    class RootRouter {}

    const appRouter = await createRouter({
      imports: [UsersFeatureModule, BillingFeatureModule],
      providers: [RootRouter],
    });
    const caller = appRouter.createCaller({ trace: [] }) as Record<string, any>;

    await expect(caller.rootRouter.users.list()).resolves.toEqual([
      'global',
      'users',
    ]);
    await expect(caller.rootRouter.billing.list()).resolves.toEqual([
      'global',
      'billing',
    ]);
  });

  it('uses the implementation module for a mounted useExisting provider', async () => {
    class UsersAlias extends UsersProcedures {}

    @Router({ nested: { users: UsersAlias } })
    class RootRouter {}

    const appRouter = await createRouter({
      imports: [UsersModule],
      providers: [
        RootRouter,
        { provide: UsersAlias, useExisting: UsersProcedures },
        {
          provide: ListMiddleware,
          useValue: {
            use: () => {
              throw new Error('wrong module');
            },
          },
        },
      ],
    });
    const caller = appRouter.createCaller({ trace: [] }) as Record<string, any>;

    await expect(caller.rootRouter.users.list({ limit: 6 })).resolves.toEqual({
      result: 'users:6',
      trace: ['global', 'users', 'users:0'],
      path: 'rootRouter.users.list',
    });
  });

  it('uses the referenced class metadata and its class-token replacement instance', async () => {
    class Replacement {
      readonly prefix = 'replacement';

      read(id: string) {
        return `${this.prefix}:${id}`;
      }
    }

    class Contract {
      @Query({ input: z.object({ id: z.string() }) })
      read(@Input('id') id: string) {
        return `initial:${id}`;
      }
    }

    class OtherContract extends Contract {}

    @Router({ nested: { custom: Contract, value: OtherContract } })
    class RootRouter {}

    const appRouter = await createRouter({
      providers: [
        RootRouter,
        { provide: Contract, useClass: Replacement },
        {
          provide: OtherContract,
          useValue: { prefix: 'value', read: Replacement.prototype.read },
        },
      ],
    });
    const caller = appRouter.createCaller({ trace: [] }) as Record<string, any>;

    await expect(caller.rootRouter.custom.read({ id: 'one' })).resolves.toBe(
      'replacement:one',
    );
    await expect(caller.rootRouter.value.read({ id: 'two' })).resolves.toBe(
      'value:two',
    );
  });

  it.each([false, true])(
    'merges disjoint contributions at a shared path when reversed is %s',
    async (reverse) => {
      class UserDetails {
        @Query()
        details() {
          return 'details';
        }
      }

      @Router({ alias: 'Shared Area', nested: { users: PaidProcedures } })
      class FirstRouter {
        @Query()
        first() {
          return 'first';
        }
      }

      @Router({ alias: 'sharedArea', nested: { users: UserDetails } })
      class SecondRouter {
        @Query()
        second() {
          return 'second';
        }
      }

      const roots = [FirstRouter, SecondRouter];
      const appRouter = await createRouter({
        providers: [
          ...(reverse ? roots.reverse() : roots),
          PaidProcedures,
          UserDetails,
        ],
      });
      expect(Object.keys(appRouter._def.procedures).sort()).toEqual([
        'sharedArea.first',
        'sharedArea.second',
        'sharedArea.users.details',
        'sharedArea.users.list',
      ]);
    },
  );

  it('identifies a circular nested map at its public path', async () => {
    const nested: NestedRouterMap = {};
    nested.again = nested;
    @Router({ nested })
    class LoopRouter {}

    const factory = await createFactory({ providers: [LoopRouter] });
    expect(() => factory.serializeAppRoutes(t.router, t.procedure)).toThrow(
      'Circular nested router map at "loopRouter.again".',
    );
  });

  it('identifies a missing class token even when the implementation uses a name token', async () => {
    const factory = await createFactory({
      providers: [
        PortalRouter,
        { provide: 'users', useValue: new UsersProcedures(new UsersService()) },
      ],
    });

    expect(() => factory.serializeAppRoutes(t.router, t.procedure)).toThrow(
      'No Nest provider registered for UsersProcedures at "portalRouter.users".',
    );
  });

  it('identifies an ambiguous class token across feature modules', async () => {
    @Module({ providers: [UsersService, UsersProcedures] })
    class AnotherUsersModule {}

    const factory = await createFactory({
      imports: [UsersModule, AnotherUsersModule],
      providers: [PortalRouter],
    });

    expect(() => factory.serializeAppRoutes(t.router, t.procedure)).toThrow(
      'Multiple Nest providers registered for UsersProcedures at "portalRouter.users" (UsersModule, AnotherUsersModule).',
    );
  });

  it('identifies a request-scoped mount at startup', async () => {
    @Injectable({ scope: Scope.REQUEST })
    class ScopedProcedures extends PaidProcedures {}

    @Router({ nested: { scoped: ScopedProcedures } })
    class RootRouter {}

    const factory = await createFactory({
      providers: [RootRouter, ScopedProcedures],
    });

    expect(() => factory.serializeAppRoutes(t.router, t.procedure)).toThrow(
      'Expected a singleton Nest provider for ScopedProcedures at "rootRouter.scoped".',
    );
  });

  it('reports the full path for duplicate procedures under a merged group', async () => {
    @Router({ alias: 'portalRouter', nested: { users: UsersProcedures } })
    class DuplicateRouter {}

    const factory = await createFactory({
      imports: [UsersModule],
      providers: [PortalRouter, DuplicateRouter],
    });

    expect(() => factory.serializeAppRoutes(t.router, t.procedure)).toThrow(
      'Duplicate tRPC procedure at "portalRouter.users.list".',
    );
  });

  it.each([false, true])(
    'reports a procedure/router collision when reversed is %s',
    async (reverse) => {
      @Router({
        alias: 'portalRouter',
        nested: { users: { list: PaidProcedures } },
      })
      class ConflictRouter {}

      const roots = [PortalRouter, ConflictRouter];
      const factory = await createFactory({
        imports: [UsersModule],
        providers: reverse ? roots.reverse() : roots,
      });

      expect(() => factory.serializeAppRoutes(t.router, t.procedure)).toThrow(
        'tRPC procedure and router conflict at "portalRouter.users.list".',
      );
    },
  );
});
