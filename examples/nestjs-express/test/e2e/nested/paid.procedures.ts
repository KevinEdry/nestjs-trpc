import { Query, Router } from 'nestjs-trpc';
import { z } from 'zod';

export const inputSchema = z.string().optional();

@Router({ alias: 'paid' })
export class UsersProcedures {
  @Query({ input: inputSchema })
  plan(): 'paid' {
    return 'paid';
  }
}
