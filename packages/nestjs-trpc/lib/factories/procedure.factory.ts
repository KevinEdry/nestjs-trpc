import { Inject, Injectable } from '@nestjs/common';
import type { LoggerService } from '@nestjs/common';
import { MetadataScanner, ModuleRef } from '@nestjs/core';
import type { Module } from '@nestjs/core/injector/module';
import {
  MIDDLEWARES_KEY,
  PROCEDURE_METADATA_KEY,
  PROCEDURE_PARAM_METADATA_KEY,
  PROCEDURE_TYPE_KEY,
  TRPC_LOGGER,
} from '../trpc.constants';
import {
  ProcedureFactoryMetadata,
  ProcedureImplementation,
  ProcedureParamDecorator,
  ProcedureParamDecoratorType,
  TRPCPublicProcedure,
} from '../interfaces/factory.interface';
import { ProcedureOptions, TRPCMiddleware } from '../interfaces';
import type { Class, Constructor } from 'type-fest';
import { ProcedureType } from '../trpc.enum';

type Middleware = Constructor<TRPCMiddleware> | Class<TRPCMiddleware>;

interface MiddlewareScope {
  middlewares: Middleware[];
  module?: Module;
}

// ModuleRef.get cannot follow imports while keeping provider lookup scoped.
function findImportedMiddlewareOwner(
  module: Module,
  middleware: Middleware,
  visited = new Set<Module>(),
  reexportsOnly = false,
): Module | undefined {
  let owner: Module | undefined;
  for (const imported of module.imports) {
    if (
      visited.has(imported) ||
      (reexportsOnly && !module.exports.has(imported.metatype))
    ) {
      continue;
    }
    visited.add(imported);
    if (
      imported.exports.has(middleware) &&
      imported.providers.has(middleware)
    ) {
      owner = imported;
    } else {
      const reexported = findImportedMiddlewareOwner(
        imported,
        middleware,
        visited,
        true,
      );
      if (reexported) {
        return reexported;
      }
    }
  }
  return owner;
}

@Injectable()
export class ProcedureFactory {
  constructor(
    @Inject(TRPC_LOGGER) private readonly logger: LoggerService,
    @Inject(MetadataScanner) private readonly metadataScanner: MetadataScanner,
    @Inject(ModuleRef) private readonly moduleRef: ModuleRef,
  ) {}

  getProcedures(
    prototype: Record<string, (...args: Array<unknown>) => unknown>,
  ): Array<ProcedureFactoryMetadata> {
    const methodNames = this.metadataScanner.getAllMethodNames(prototype);

    return methodNames
      .map((name) => this.extractProcedureMetadata(name, prototype))
      .filter((procedure) => procedure.type != null);
  }

  private extractProcedureParams(
    prototype: object,
    name: string,
  ): Array<ProcedureParamDecorator> {
    return Reflect.getMetadata(PROCEDURE_PARAM_METADATA_KEY, prototype, name);
  }

  private extractProcedureMetadata(
    name: string,
    prototype: Record<string, ProcedureImplementation>,
  ): ProcedureFactoryMetadata {
    const callback = prototype[name];

    const type = Reflect.getMetadata(PROCEDURE_TYPE_KEY, callback);
    const metadata = Reflect.getMetadata(PROCEDURE_METADATA_KEY, callback);

    const middlewares: Middleware[] =
      Reflect.getMetadata(MIDDLEWARES_KEY, callback) ?? [];

    return {
      input: metadata?.input,
      output: metadata?.output,
      meta: metadata?.meta,
      middlewares,
      type,
      name,
      implementation: callback,
      params: this.extractProcedureParams(prototype, name),
    };
  }

  serializeProcedures(
    procedures: Array<ProcedureFactoryMetadata>,
    instance: any,
    path: string,
    procedureBuilder: TRPCPublicProcedure,
    routerMiddlewares: Middleware[],
    owner?: { module: Module; inherited?: MiddlewareScope },
  ): Record<string, any> {
    const serializedProcedures = Object.create(null);

    for (const procedure of procedures) {
      const { input, output, meta, type, middlewares, name, params } =
        procedure;

      const local = {
        middlewares: [...routerMiddlewares, ...middlewares],
        module: owner?.module,
      };
      const procedureInstance = this.createProcedureInstance(
        procedureBuilder,
        owner?.inherited ? [owner.inherited, local] : [local],
      );

      serializedProcedures[name] = this.createSerializedProcedure(
        procedureInstance,
        name,
        input,
        output,
        meta,
        type,
        instance,
        params,
      );

      this.logger.log(
        `Mapped {${type}, ${path}.${name}} route.`,
        'Router Factory',
      );
    }

    return serializedProcedures;
  }

  private createProcedureInstance(
    procedure: TRPCPublicProcedure,
    scopes: MiddlewareScope[],
  ): TRPCPublicProcedure {
    const instances = new Set<TRPCMiddleware>();

    for (const { middlewares, module } of scopes) {
      for (const middleware of new Set(middlewares)) {
        const owner = module?.providers.has(middleware)
          ? module
          : module && findImportedMiddlewareOwner(module, middleware);
        const instance: TRPCMiddleware = owner
          ? owner
              .getProviderByKey<ModuleRef>(ModuleRef)
              .instance.get(middleware, { strict: true })
          : this.moduleRef.get(middleware, { strict: false });
        if (typeof instance.use === 'function' && !instances.has(instance)) {
          instances.add(instance);
          //@ts-expect-error this is expected since the type is correct.
          procedure = procedure.use((opts) => instance.use(opts));
        }
      }
    }
    return procedure;
  }

  private serializeProcedureParams(
    opts: ProcedureOptions,
    params: Array<ProcedureParamDecorator> | undefined,
  ): Array<undefined | unknown> {
    if (params == null) {
      return [];
    }
    return new Array(Math.max(...params.map((val) => val.index)) + 1)
      .fill(undefined)
      .map((_val, idx) => {
        const param = params.find((param) => param.index === idx);
        if (param == null) {
          return undefined;
        }
        if (param.type === ProcedureParamDecoratorType.Input) {
          return param['key'] != null
            ? opts[param.type]?.[param['key']]
            : opts[param.type];
        }
        if (param.type === ProcedureParamDecoratorType.Options) {
          return opts;
        }
        return opts[param.type];
      });
  }

  private createSerializedProcedure(
    procedureInstance: TRPCPublicProcedure,
    procedureName: string,
    input: any,
    output: any,
    meta: Record<string, unknown> | undefined,
    type: string,
    routerInstance: Record<string, (...args: any[]) => any>,
    params: Array<ProcedureParamDecorator> | undefined,
  ): any {
    const procedureWithMeta = meta
      ? procedureInstance.meta(meta)
      : procedureInstance;
    const procedureWithInput = input
      ? procedureWithMeta.input(input)
      : procedureWithMeta;
    const procedureWithOutput = output
      ? procedureWithInput.output(output)
      : procedureWithInput;

    const procedureInvocation = (opts: ProcedureOptions) => {
      return routerInstance[procedureName](
        ...this.serializeProcedureParams(opts, params),
      );
    };

    if (type === ProcedureType.Mutation) {
      return procedureWithOutput.mutation(procedureInvocation as any);
    }
    if (type === ProcedureType.Subscription) {
      return procedureWithOutput.subscription(procedureInvocation as any);
    }
    return procedureWithOutput.query(procedureInvocation as any);
  }
}
