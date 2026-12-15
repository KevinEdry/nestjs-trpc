import { Injectable } from '@nestjs/common';
import { Query } from 'nestjs-trpc';
import { z } from 'zod';

@Injectable()
export class PaidUsersProcedures {
  @Query({ output: z.number() })
  count() {
    return 0;
  }
}
