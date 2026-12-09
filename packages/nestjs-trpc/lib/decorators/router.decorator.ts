import { SetMetadata } from '@nestjs/common';
import type { Type } from '@nestjs/common';
import { ROUTER_METADATA_KEY } from '../trpc.constants';

export interface NestedRouterMap {
  [key: string]:
    | Type<unknown>
    | NestedRouterMap
    | { procedures: Type<unknown>; nested?: NestedRouterMap };
}

export interface RouterOptions {
  alias?: string;
  nested?: NestedRouterMap;
}

/**
 * Decorator that marks a class as a TRPC router that can receive inbound
 * requests and produce responses.
 *
 * An TRPC Router responds to inbound HTTP Requests and produces HTTP Responses.
 * It defines a class that provides the context for one or more related procedures that correspond to HTTP request methods and associated routes
 * for example `Query /trpc/userRouter.getUsers`, `Mutation /trpc/userRouter.createUser`.
 *
 *
 * @param {object} args configuration object specifying:
 * - `alias` - string that defines a router alias. The alias is used both in the auto schema file generation, and for the actual api access.
 * - `nested` - map of public route names to procedure providers or nested route groups.
 *
 * @see [Routers](https://nestjs-trpc.io/docs/routers)
 *
 * @publicApi
 */
export function Router(args?: RouterOptions): ClassDecorator {
  return SetMetadata(ROUTER_METADATA_KEY, { alias: args?.alias, ...args });
}
