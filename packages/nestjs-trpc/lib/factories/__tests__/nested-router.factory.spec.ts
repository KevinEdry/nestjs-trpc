import { Injectable, Module, Scope } from '@nestjs/common';
import { MetadataScanner } from '@nestjs/core';
import { Test } from '@nestjs/testing';
import { initTRPC } from '@trpc/server';
import { z } from 'zod';
import { RouterFactory } from '../router.factory';
import { ProcedureFactory } from '../procedure.factory';
import { TRPC_LOGGER } from '../../trpc.constants';
import { Mutation, Query, Router, UseMiddlewares } from '../../decorators';
import type { MiddlewareOptions, TRPCMiddleware } from '../../interfaces';

const { router, procedure } = initTRPC.context().create();

async function serialize(options: {
  imports?: Array<any>;
  providers: Array<any>;
}) {
  const testingModule = await Test.createTestingModule({
    imports: options.imports ?? [],
    providers: [
      RouterFactory,
      ProcedureFactory,
      MetadataScanner,
      { provide: TRPC_LOGGER, useValue: { log: jest.fn() } },
      ...options.providers,
    ],
  }).compile();

  const schema = testingModule
    .get(RouterFactory)
    .serializeRoutes(router, procedure);
  return { schema, caller: router(schema).createCaller({}) as any };
}

@Injectable()
class UsersProcedures {
  private readonly calls: Array<string> = [];

  @Query({ output: z.array(z.string()) })
  list() {
    this.calls.push('list');
    return this.calls;
  }

  formatName(name: string) {
    return name.toUpperCase();
  }
}

@Injectable()
class PaidUsersProcedures {
  @Query({ output: z.string() })
  list() {
    return 'paid';
  }
}

describe('RouterFactory nested procedures', () => {
  it('serves a mounted provider under the router and not at the root', async () => {
    @Router({ alias: 'admin', nested: { users: UsersProcedures } })
    class AdminRouter {}

    const { schema, caller } = await serialize({
      providers: [AdminRouter, UsersProcedures],
    });

    expect(Object.keys(schema)).toEqual(['admin']);
    await expect(caller.admin.users.list()).resolves.toEqual(['list']);
  });

  it('serves the instance Nest resolved for a provider with useClass', async () => {
    @Injectable()
    class OverrideUsersProcedures extends PaidUsersProcedures {
      list() {
        return 'override';
      }
    }

    @Router({ alias: 'admin', nested: { users: PaidUsersProcedures } })
    class AdminRouter {}

    const { caller } = await serialize({
      providers: [
        AdminRouter,
        { provide: PaidUsersProcedures, useClass: OverrideUsersProcedures },
      ],
    });

    await expect(caller.admin.users.list()).resolves.toBe('override');
  });

  it('nests groups recursively and gives an expanded level its own procedures', async () => {
    @Router({
      alias: 'admin',
      nested: {
        accounts: {
          users: {
            procedures: UsersProcedures,
            nested: { paid: PaidUsersProcedures },
          },
        },
      },
    })
    class AdminRouter {}

    const { caller } = await serialize({
      providers: [AdminRouter, UsersProcedures, PaidUsersProcedures],
    });

    await expect(caller.admin.accounts.users.list()).resolves.toEqual(['list']);
    await expect(caller.admin.accounts.users.paid.list()).resolves.toBe('paid');
  });

  it('shares one provider instance between several mounts', async () => {
    @Router({ alias: 'admin', nested: { users: UsersProcedures } })
    class AdminRouter {}

    @Router({ alias: 'portal', nested: { members: UsersProcedures } })
    class PortalRouter {}

    const { caller } = await serialize({
      providers: [AdminRouter, PortalRouter, UsersProcedures],
    });

    await caller.admin.users.list();
    await expect(caller.portal.members.list()).resolves.toEqual([
      'list',
      'list',
    ]);
  });

  it('exposes only decorated methods of a mounted provider', async () => {
    @Router({ alias: 'admin', nested: { users: UsersProcedures } })
    class AdminRouter {}

    const { schema } = await serialize({
      providers: [AdminRouter, UsersProcedures],
    });

    expect(Object.keys(schema.admin.users)).toEqual(['list']);
  });

  it('runs router, provider and procedure middlewares from outer to inner', async () => {
    const order: Array<string> = [];
    const recordingMiddleware = (name: string) => {
      @Injectable()
      class RecordingMiddleware implements TRPCMiddleware {
        use(opts: MiddlewareOptions) {
          order.push(name);
          return opts.next();
        }
      }
      return RecordingMiddleware;
    };
    const RouterMiddleware = recordingMiddleware('router');
    const ProviderMiddleware = recordingMiddleware('provider');
    const ProcedureMiddleware = recordingMiddleware('procedure');

    @Injectable()
    @UseMiddlewares(ProviderMiddleware)
    class GuardedProcedures {
      @Mutation()
      @UseMiddlewares(ProcedureMiddleware)
      run() {
        return 'ok';
      }
    }

    @Router({ alias: 'admin', nested: { jobs: { guarded: GuardedProcedures } } })
    @UseMiddlewares(RouterMiddleware)
    class AdminRouter {}

    const { caller } = await serialize({
      providers: [
        AdminRouter,
        GuardedProcedures,
        RouterMiddleware,
        ProviderMiddleware,
        ProcedureMiddleware,
      ],
    });

    await caller.admin.jobs.guarded.run();
    expect(order).toEqual(['router', 'provider', 'procedure']);
  });

  it('keeps the current overwrite for routers without nested that share an alias', async () => {
    @Router({ alias: 'users' })
    class FirstUsersRouter {
      @Query()
      first() {
        return 1;
      }
    }

    @Router({ alias: 'users' })
    class SecondUsersRouter {
      @Query()
      second() {
        return 2;
      }
    }

    const { schema } = await serialize({
      providers: [FirstUsersRouter, SecondUsersRouter],
    });

    expect(Object.keys(schema.users)).toEqual(['second']);
  });

  it('rejects a nested key that is also a procedure of the router', async () => {
    @Router({ alias: 'admin', nested: { list: PaidUsersProcedures } })
    class AdminRouter {
      @Query()
      list() {
        return [];
      }
    }

    await expect(
      serialize({ providers: [AdminRouter, PaidUsersProcedures] }),
    ).rejects.toThrow('"admin.list" is both a procedure and a nested router.');
  });

  it('rejects a provider that is not registered in any module', async () => {
    @Router({ alias: 'admin', nested: { users: UsersProcedures } })
    class AdminRouter {}

    await expect(serialize({ providers: [AdminRouter] })).rejects.toThrow(
      '"admin.users" mounts UsersProcedures, which is not registered as a provider in any module.',
    );
  });

  it('rejects a provider registered in several modules', async () => {
    @Module({ providers: [UsersProcedures] })
    class FirstModule {}

    @Module({ providers: [UsersProcedures] })
    class SecondModule {}

    @Router({ alias: 'admin', nested: { users: UsersProcedures } })
    class AdminRouter {}

    await expect(
      serialize({ imports: [FirstModule, SecondModule], providers: [AdminRouter] }),
    ).rejects.toThrow(
      '"admin.users" mounts UsersProcedures, which is registered in several modules (FirstModule, SecondModule).',
    );
  });

  it('rejects a request-scoped provider', async () => {
    @Injectable({ scope: Scope.REQUEST })
    class ScopedProcedures {
      @Query()
      list() {
        return [];
      }
    }

    @Router({ alias: 'admin', nested: { scoped: ScopedProcedures } })
    class AdminRouter {}

    await expect(
      serialize({ providers: [AdminRouter, ScopedProcedures] }),
    ).rejects.toThrow(
      '"admin.scoped" mounts ScopedProcedures, which is request-scoped or transient.',
    );
  });

  it('rejects a nested map that contains itself', async () => {
    const group: Record<string, any> = {};
    group.again = group;

    @Router({ alias: 'admin', nested: { group } })
    class AdminRouter {}

    await expect(serialize({ providers: [AdminRouter] })).rejects.toThrow(
      'Circular nested router map at "admin.group.again".',
    );
  });

  it('rejects an undefined class, as left by a circular import', async () => {
    @Router({ alias: 'admin', nested: { users: undefined as any } })
    class AdminRouter {}

    await expect(serialize({ providers: [AdminRouter] })).rejects.toThrow(
      'Invalid nested router entry at "admin.users".',
    );
  });

  it('rejects a key with a dot', async () => {
    @Router({ alias: 'admin', nested: { 'users.paid': PaidUsersProcedures } })
    class AdminRouter {}

    await expect(
      serialize({ providers: [AdminRouter, PaidUsersProcedures] }),
    ).rejects.toThrow('Invalid nested router key at "admin.users.paid".');
  });

  it('rejects an expanded level with keys besides procedures and nested', async () => {
    @Router({
      alias: 'admin',
      nested: {
        users: { procedures: UsersProcedures, paid: PaidUsersProcedures } as any,
      },
    })
    class AdminRouter {}

    await expect(
      serialize({ providers: [AdminRouter, UsersProcedures, PaidUsersProcedures] }),
    ).rejects.toThrow(
      '"admin.users" combines "procedures" with other keys. Put child routes under "nested".',
    );
  });
});
