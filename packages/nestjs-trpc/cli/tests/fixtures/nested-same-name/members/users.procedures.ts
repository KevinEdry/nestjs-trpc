import { Query } from 'nestjs-trpc';

export class UsersProcedures {
  @Query()
  list(): number {
    return 1;
  }
}
