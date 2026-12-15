import { Inject, Injectable } from '@nestjs/common';
import { Ctx, Input, Mutation, Query, UseMiddlewares } from 'nestjs-trpc';
import { z } from 'zod';
import { UserService } from '../user.service';
import { AccountsMiddleware, RenameMiddleware } from './accounts.middleware';

@Injectable()
@UseMiddlewares(AccountsMiddleware)
export class AccountsProcedures {
  private calls = 0;

  constructor(@Inject(UserService) private readonly userService: UserService) {}

  @Query({
    output: z.object({
      name: z.string(),
      calls: z.number(),
      middlewares: z.array(z.string()),
    }),
  })
  async list(@Ctx() ctx: { middlewares: Array<string> }) {
    const user = await this.userService.getUser('1');
    this.calls += 1;
    return { name: user.name, calls: this.calls, middlewares: ctx.middlewares };
  }

  @Mutation({
    input: z.object({ name: z.string() }),
    output: z.object({ name: z.string(), middlewares: z.array(z.string()) }),
  })
  @UseMiddlewares(RenameMiddleware)
  rename(
    @Input('name') name: string,
    @Ctx() ctx: { middlewares: Array<string> },
  ) {
    return { name: name.trim(), middlewares: ctx.middlewares };
  }
}
