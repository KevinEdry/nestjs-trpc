import { Module } from '@nestjs/common';
import { UserRouter } from './user.router';
import { EventRouter } from './event.router';
import { TRPCModule } from 'nestjs-trpc';
import { UserService } from './user.service';
import { ProtectedMiddleware } from './protected.middleware';
import { AppContext } from './app.context';
import { TrpcPanelController } from './trpc-panel.controller';
import { AdminRouter } from './admin.router';
import { AccountsModule } from './admin/accounts.module';

@Module({
  imports: [
    TRPCModule.forRoot({
      context: AppContext,
    }),
    AccountsModule,
  ],
  controllers: [TrpcPanelController],
  providers: [
    UserRouter,
    EventRouter,
    AdminRouter,
    AppContext,
    UserService,
    ProtectedMiddleware,
  ],
})
export class AppModule {}
