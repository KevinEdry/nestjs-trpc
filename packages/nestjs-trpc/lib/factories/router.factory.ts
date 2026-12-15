import { Inject, Injectable } from '@nestjs/common';
import type { Type } from '@nestjs/common';
import type { LoggerService } from '@nestjs/common';
import { ModulesContainer } from '@nestjs/core';
import { InstanceWrapper } from '@nestjs/core/injector/instance-wrapper';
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
import { TRPCMiddleware } from '../interfaces';
import { ProcedureFactory } from './procedure.factory';
import { Class, Constructor } from 'type-fest';
import type {
  NestedRouterEntry,
  NestedRouterMap,
} from '../decorators/router.decorator';

@Injectable()
export class RouterFactory {
  constructor(
    @Inject(TRPC_LOGGER) private readonly logger: LoggerService,
    @Inject(ModulesContainer)
    private readonly modulesContainer: ModulesContainer,
    private readonly procedureFactory: ProcedureFactory,
  ) {}

  getRouters(): Array<RouterInstance> {
    const routers: Array<RouterInstance> = [];

    this.modulesContainer.forEach((moduleRef) => {
      moduleRef.providers.forEach((wrapper: InstanceWrapper) => {
        const router = this.extractRouterFromWrapper(wrapper);
        if (router != null) {
          routers.push(router);
        }
      });
    });

    return routers;
  }

  private extractRouterFromWrapper(
    wrapper: InstanceWrapper,
  ): RouterInstance | null {
    const { instance, name } = wrapper;

    if (instance == null) {
      return null;
    }

    const router = Reflect.getMetadata(
      ROUTER_METADATA_KEY,
      instance.constructor,
    );

    if (router == null) {
      return null;
    }

    const middlewares: Array<
      Class<TRPCMiddleware> | Constructor<TRPCMiddleware>
    > = Reflect.getMetadata(MIDDLEWARES_KEY, instance.constructor) || [];

    return {
      name,
      instance,
      alias: router.alias,
      middlewares: middlewares,
      nested: router.nested,
    };
  }

  serializeRoutes(
    router: TRPCRouter,
    procedure: TRPCPublicProcedure,
  ): Record<string, any> {
    const routers = this.getRouters();
    const routerSchema = Object.create({});

    routers.forEach((route) => {
      const { instance, name, middlewares, alias } = route;
      const camelCasedRouterName = camelCase(alias ?? name);
      const prototype = Object.getPrototypeOf(instance);

      const procedures = this.procedureFactory.getProcedures(
        instance,
        prototype,
      );

      this.logger.log(
        `Router ${name} as ${camelCasedRouterName}.`,
        'Router Factory',
      );

      const routerProcedures = this.procedureFactory.serializeProcedures(
        procedures,
        instance,
        camelCasedRouterName,
        procedure,
        middlewares,
      );

      routerSchema[camelCasedRouterName] =
        route.nested == null
          ? routerProcedures
          : this.mountNestedProcedures(
              routerProcedures,
              route.nested,
              { path: [camelCasedRouterName], middlewares, procedure },
              new Set(),
            );
    });

    return routerSchema;
  }

  private mountNestedProcedures(
    node: RouterNode,
    nested: NestedRouterMap,
    mount: NestedMount,
    ancestorMaps: Set<object>,
  ): RouterNode {
    if (ancestorMaps.has(nested)) {
      throw new Error(`Circular nested router map at "${pathOf(mount)}".`);
    }
    const mapsOnPath = new Set(ancestorMaps).add(nested);

    Object.entries(nested).forEach(([key, entry]) => {
      const childMount = { ...mount, path: [...mount.path, key] };
      if (key === '' || key.includes('.')) {
        throw new Error(
          `Invalid nested router key at "${pathOf(childMount)}". Keys cannot be empty or contain a dot.`,
        );
      }
      if (hasOwnKey(node, key)) {
        throw new Error(
          `"${pathOf(childMount)}" is both a procedure and a nested router.`,
        );
      }

      const { procedures, children } = toNestedLevel(entry, childMount);
      const childNode: RouterNode = {};
      if (procedures != null) {
        this.addMountedProcedures(childNode, procedures, childMount);
      }
      if (children != null) {
        this.mountNestedProcedures(childNode, children, childMount, mapsOnPath);
      }
      node[key] = childNode;
    });

    return node;
  }

  private addMountedProcedures(
    node: RouterNode,
    proceduresClass: Type<unknown>,
    mount: NestedMount,
  ): void {
    const instance = this.resolveMountedInstance(proceduresClass, mount);
    const classMiddlewares: RouterInstance['middlewares'] =
      Reflect.getMetadata(MIDDLEWARES_KEY, proceduresClass) || [];

    // A provider can have helper methods; only decorated ones become endpoints.
    const procedures = this.procedureFactory
      .getProcedures(instance, proceduresClass.prototype)
      .filter((procedure) => procedure.type != null);

    this.logger.log(
      `Mounted ${proceduresClass.name} at ${pathOf(mount)}.`,
      'Router Factory',
    );

    const serialized = this.procedureFactory.serializeProcedures(
      procedures,
      instance,
      pathOf(mount),
      mount.procedure,
      [...mount.middlewares, ...classMiddlewares],
    );

    Object.assign(node, serialized);
  }

  private resolveMountedInstance(
    proceduresClass: Type<unknown>,
    mount: NestedMount,
  ): object {
    const registrations = [...this.modulesContainer.values()].flatMap(
      (moduleRef) => {
        const wrapper = moduleRef.providers.get(proceduresClass);
        return wrapper == null ? [] : [{ moduleRef, wrapper }];
      },
    );
    const mounted = `"${pathOf(mount)}" mounts ${proceduresClass.name}`;

    if (registrations.length === 0) {
      throw new Error(
        `${mounted}, which is not registered as a provider in any module.`,
      );
    }
    if (registrations.length > 1) {
      const moduleNames = registrations
        .map(({ moduleRef }) => moduleRef.metatype?.name)
        .join(', ');
      throw new Error(
        `${mounted}, which is registered in several modules (${moduleNames}). Register it in one module so every mount shares one instance.`,
      );
    }

    const { wrapper } = registrations[0];
    if (wrapper.isTransient || !wrapper.isDependencyTreeStatic()) {
      throw new Error(
        `${mounted}, which is request-scoped or transient. Mounted procedures need a singleton provider.`,
      );
    }

    return wrapper.instance as object;
  }
}

type RouterNode = Record<string, any>;

interface NestedMount {
  path: Array<string>;
  middlewares: RouterInstance['middlewares'];
  procedure: TRPCPublicProcedure;
}

interface NestedLevel {
  procedures?: Type<unknown>;
  children?: NestedRouterMap;
}

function toNestedLevel(
  entry: NestedRouterEntry,
  mount: NestedMount,
): NestedLevel {
  if (typeof entry === 'function') {
    return { procedures: entry };
  }
  if (typeof entry !== 'object' || entry == null) {
    throw new Error(
      `Invalid nested router entry at "${pathOf(mount)}". Use a provider class or an object.`,
    );
  }
  if (typeof entry.procedures !== 'function') {
    return { children: entry as NestedRouterMap };
  }

  const { procedures, nested, ...unexpected } = entry as {
    procedures: Type<unknown>;
    nested?: NestedRouterMap;
  };
  if (Object.keys(unexpected).length > 0) {
    throw new Error(
      `"${pathOf(mount)}" combines "procedures" with other keys. Put child routes under "nested".`,
    );
  }
  return { procedures, children: nested };
}

function pathOf(mount: NestedMount): string {
  return mount.path.join('.');
}

function hasOwnKey(node: RouterNode, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(node, key);
}
