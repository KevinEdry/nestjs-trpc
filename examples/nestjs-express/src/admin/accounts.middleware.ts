import { Injectable } from '@nestjs/common';
import { MiddlewareOptions, TRPCMiddleware } from 'nestjs-trpc';

@Injectable()
export class AccountsMiddleware implements TRPCMiddleware {
  use(opts: MiddlewareOptions<{ ben?: number }>) {
    const middlewares =
      opts.ctx.ben === 1 ? ['admin', 'accounts'] : ['accounts'];
    return opts.next({ ctx: { middlewares } });
  }
}

@Injectable()
export class RenameMiddleware implements TRPCMiddleware {
  use(opts: MiddlewareOptions<{ middlewares?: Array<string> }>) {
    const middlewares = [...(opts.ctx.middlewares ?? []), 'rename'];
    return opts.next({ ctx: { middlewares } });
  }
}
