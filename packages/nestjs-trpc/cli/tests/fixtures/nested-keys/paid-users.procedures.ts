import { Query } from 'nestjs-trpc';

export class PaidUsersProcedures {
  @Query()
  list(): Array<string> {
    return [];
  }
}
