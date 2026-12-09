import { Inject, Injectable, Scope } from '@nestjs/common';
import type { LoggerService, Type } from '@nestjs/common';
import { ModulesContainer } from '@nestjs/core';
import type { InstanceWrapper } from '@nestjs/core/injector/instance-wrapper';
import type { Module } from '@nestjs/core/injector/module';
import type { TRPCRouterRecord } from '@trpc/server';
import { camelCase } from 'lodash';
import {
  MIDDLEWARES_KEY,
  ROUTER_METADATA_KEY,
  TRPC_LOGGER,
} from '../trpc.constants';
import {
  RouterInstance,
  TRPCPublicProcedure,
  TRPCRouter,
} from '../interfaces/factory.interface';
import { ProcedureFactory } from './procedure.factory';
import type {
  NestedRouterMap,
  RouterOptions,
} from '../decorators/router.decorator';

interface ProcedureProvider extends Pick<
  RouterInstance,
  'instance' | 'middlewares'
> {
  module: Module;
  prototype: Record<string, (...args: unknown[]) => unknown>;
}

interface DiscoveredRouter extends RouterInstance, ProcedureProvider {
  nested?: NestedRouterMap;
  isAlias?: boolean;
  scope?: Scope;
}

type NestedRouterGroup = Exclude<NestedRouterMap[string], Type<unknown>>;

function isProviderMount(group: NestedRouterGroup): group is {
  procedures: Type<unknown>;
  nested?: NestedRouterMap;
} {
  return (
    Object.prototype.hasOwnProperty.call(group, 'procedures') &&
    typeof group.procedures === 'function'
  );
}

function providerOwner(wrapper: InstanceWrapper): Module | undefined {
  while (wrapper.isAlias) {
    const [target] = wrapper.getCtorMetadata() ?? [];
    if (!target) {
      break;
    }
    wrapper = target;
  }
  return wrapper.host;
}

@Injectable()
export class RouterFactory {
  constructor(
    @Inject(TRPC_LOGGER) private readonly logger: LoggerService,
    @Inject(ModulesContainer)
    private readonly modulesContainer: ModulesContainer,
    private readonly procedureFactory: ProcedureFactory,
  ) {}

  getRouters(): DiscoveredRouter[] {
    const routers: DiscoveredRouter[] = [];

    this.modulesContainer.forEach((moduleRef) => {
      moduleRef.providers.forEach((wrapper: InstanceWrapper) => {
        const router = this.extractRouterFromWrapper(wrapper, moduleRef);
        if (router != null) {
          routers.push(router);
        }
      });
    });

    return routers;
  }

  private extractRouterFromWrapper(
    wrapper: InstanceWrapper,
    module: Module,
  ): DiscoveredRouter | null {
    const { instance, name } = wrapper;

    if (instance == null || typeof instance.constructor !== 'function') {
      return null;
    }

    const router: RouterOptions | undefined = Reflect.getMetadata(
      ROUTER_METADATA_KEY,
      instance.constructor,
    );

    if (router == null) {
      return null;
    }

    return {
      name,
      instance,
      module: providerOwner(wrapper) ?? module,
      prototype: Object.getPrototypeOf(instance),
      isAlias: wrapper.isAlias,
      scope: wrapper.scope,
      alias: router.alias,
      nested: router.nested,
      middlewares:
        Reflect.getMetadata(MIDDLEWARES_KEY, instance.constructor) ?? [],
    };
  }

  serializeRoutes(
    _router: TRPCRouter,
    procedure: TRPCPublicProcedure,
  ): TRPCRouterRecord {
    const routerSchema: TRPCRouterRecord = Object.create(null);
    const roots = this.getRouters();

    for (const root of roots) {
      const path = camelCase(root.alias ?? root.name);
      if (
        root.isAlias &&
        roots.some(
          (other) =>
            !other.isAlias &&
            other.instance === root.instance &&
            camelCase(other.alias ?? other.name) === path,
        )
      ) {
        continue;
      }
      if (root.scope === Scope.REQUEST || root.scope === Scope.TRANSIENT) {
        throw new Error(
          `Expected a singleton Nest provider for ${root.name} at "${path}".`,
        );
      }
      const branch = this.getBranch(routerSchema, path, path);

      this.logger.log(`Router ${root.name} as ${path}.`, 'Router Factory');

      this.addProcedures(branch, path, procedure, root);
      if (root.nested) {
        this.addNestedRoutes(branch, path, root.nested, procedure, root);
      }
    }

    return routerSchema;
  }

  private addNestedRoutes(
    branch: TRPCRouterRecord,
    parentPath: string,
    nested: NestedRouterMap,
    procedure: TRPCPublicProcedure,
    root: DiscoveredRouter,
    ancestors = new Set<NestedRouterMap>(),
  ): void {
    if (ancestors.has(nested)) {
      throw new Error(`Circular nested router map at "${parentPath}".`);
    }
    ancestors.add(nested);
    for (const [key, node] of Object.entries(nested)) {
      const path = `${parentPath}.${key}`;
      if (
        !key ||
        key.includes('.') ||
        ['then', 'call', 'apply'].includes(key)
      ) {
        throw new Error(`Invalid nested tRPC router key at "${path}".`);
      }

      const child = this.getBranch(branch, key, path);
      let provider: Type<unknown> | undefined;
      let children: NestedRouterMap | undefined;
      if (typeof node === 'function') {
        provider = node;
      } else if (isProviderMount(node)) {
        provider = node.procedures;
        children = node.nested;
      } else {
        children = node;
      }

      if (provider) {
        const mount = this.resolveMount(provider, path);
        this.addProcedures(child, path, procedure, mount, root);
      }
      if (children) {
        this.addNestedRoutes(child, path, children, procedure, root, ancestors);
      }
    }
    ancestors.delete(nested);
  }

  private getBranch(
    parent: TRPCRouterRecord,
    key: string,
    path: string,
  ): TRPCRouterRecord {
    const branch = parent[key];
    if (typeof branch === 'function') {
      throw new Error(`tRPC procedure and router conflict at "${path}".`);
    }
    return (parent[key] ??= Object.create(null)) as TRPCRouterRecord;
  }

  private resolveMount(
    provider: Type<unknown>,
    path: string,
  ): ProcedureProvider {
    const matches = Array.from(this.modulesContainer.values()).flatMap(
      (module) => {
        const wrapper = module.providers.get(provider);
        return wrapper ? [{ module, wrapper }] : [];
      },
    );
    if (matches.length === 0) {
      throw new Error(
        `No Nest provider registered for ${provider.name} at "${path}".`,
      );
    }
    if (matches.length > 1) {
      const modules = matches.map(({ module }) => module.name).join(', ');
      throw new Error(
        `Multiple Nest providers registered for ${provider.name} at "${path}" (${modules}).`,
      );
    }

    const [{ module, wrapper }] = matches;
    if (
      wrapper.instance == null ||
      wrapper.scope === Scope.TRANSIENT ||
      !wrapper.isDependencyTreeStatic()
    ) {
      throw new Error(
        `Expected a singleton Nest provider for ${provider.name} at "${path}".`,
      );
    }
    return {
      instance: wrapper.instance,
      module: providerOwner(wrapper) ?? module,
      prototype: provider.prototype,
      middlewares: Reflect.getMetadata(MIDDLEWARES_KEY, provider) ?? [],
    };
  }

  private addProcedures(
    branch: TRPCRouterRecord,
    path: string,
    procedureBuilder: TRPCPublicProcedure,
    route: ProcedureProvider,
    root?: DiscoveredRouter,
  ): void {
    const procedures = this.procedureFactory.getProcedures(route.prototype);
    for (const { name } of procedures) {
      if (typeof branch[name] === 'function') {
        throw new Error(`Duplicate tRPC procedure at "${path}.${name}".`);
      }
      if (branch[name] != null) {
        throw new Error(
          `tRPC procedure and router conflict at "${path}.${name}".`,
        );
      }
    }

    const serialized = this.procedureFactory.serializeProcedures(
      procedures,
      route.instance,
      path,
      procedureBuilder,
      route.middlewares,
      { module: route.module, inherited: root },
    );
    Object.assign(branch, serialized);
  }
}
