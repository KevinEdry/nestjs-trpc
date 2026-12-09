import { Injectable, Module } from '@nestjs/common';
import { Input, Query } from 'nestjs-trpc';
import { z } from 'zod';

import { UsersProcedures as PaidUsers } from './paid.procedures';

export const inputSchema = z.object({ id: z.number() });

@Injectable()
class UsersService {
  list(id: number, call: number) {
    return [{ id, call }];
  }
}

@Injectable()
export class UsersProcedures {
  private calls = 0;

  constructor(private readonly users: UsersService) {}

  @Query({ input: inputSchema })
  list(@Input('id') id: number) {
    return this.users.list(id, ++this.calls);
  }

  helper() {}
}

@Module({ providers: [UsersService, UsersProcedures, PaidUsers] })
export class UsersModule {}
