import { Injectable } from '@nestjs/common';
import { Query } from 'nestjs-trpc';
import { z } from 'zod';

@Injectable()
export class InvoicesProcedures {
  @Query({ input: z.object({ year: z.number() }), output: z.array(z.string()) })
  list() {
    return [];
  }
}
