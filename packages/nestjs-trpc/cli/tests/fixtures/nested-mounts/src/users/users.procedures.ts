import { Injectable } from '@nestjs/common';
import { Input, Mutation, Query } from 'nestjs-trpc';
import { z } from 'zod';

const userSchema = z.object({ id: z.string(), name: z.string() });

@Injectable()
export class UsersProcedures {
  @Query({ output: z.array(userSchema) })
  list() {
    return [];
  }

  @Mutation({ input: z.object({ name: z.string() }) })
  rename(@Input('name') name: string) {
    return this.format(name);
  }

  format(name: string) {
    return name.trim();
  }
}
