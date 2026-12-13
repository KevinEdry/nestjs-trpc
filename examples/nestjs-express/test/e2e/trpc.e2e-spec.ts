import { Test, TestingModule } from '@nestjs/testing';
import { INestApplication } from '@nestjs/common';
import request from 'supertest';
import { AppModule } from '../../src/app.module';

describe('tRPC Integration (e2e)', () => {
  let app: INestApplication;

  beforeAll(async () => {
    const moduleFixture: TestingModule = await Test.createTestingModule({
      imports: [AppModule],
    }).compile();

    app = moduleFixture.createNestApplication();
    await app.init();
  });

  afterAll(async () => {
    if (app) {
      await app.close();
    }
  });

  describe('users router', () => {
    it('GET /trpc/users.getUserById should return user data', async () => {
      const input = JSON.stringify({ userId: '1' });
      const response = await request(app.getHttpServer())
        .get(`/trpc/users.getUserById?input=${encodeURIComponent(input)}`)
        .expect(200);

      expect(response.body).toHaveProperty('result');
      expect(response.body.result).toHaveProperty('data');
      expect(response.body.result.data).toHaveProperty('name');
      expect(response.body.result.data).toHaveProperty('email');
    });

    it('GET /trpc/users.getUserById with different userId should return user data', async () => {
      const input = JSON.stringify({ userId: 'test-user-123' });
      const response = await request(app.getHttpServer())
        .get(`/trpc/users.getUserById?input=${encodeURIComponent(input)}`)
        .expect(200);

      expect(response.body).toHaveProperty('result');
      expect(response.body.result).toHaveProperty('data');
    });

    it('GET /trpc/users.getUserById without input should return error', async () => {
      const response = await request(app.getHttpServer())
        .get('/trpc/users.getUserById')
        .expect(400);

      expect(response.body).toHaveProperty('error');
    });
  });

  describe('nested procedures', () => {
    const getAccounts = (path: string) =>
      request(app.getHttpServer()).get(`/trpc/${path}`).expect(200);

    it('serves one provider instance at every mounted path', async () => {
      const first = await getAccounts('admin.accounts.list');
      const second = await getAccounts('admin.support.accounts.list');

      expect(second.body.result.data.calls).toBe(
        first.body.result.data.calls + 1,
      );
    });

    it('runs the router middleware before the provider middleware', async () => {
      const response = await getAccounts('admin.accounts.list');

      expect(response.body.result.data).toMatchObject({
        name: expect.any(String),
        middlewares: ['admin', 'accounts'],
      });
    });

    it('serves the procedures and children of a { procedures, nested } level', async () => {
      await getAccounts('admin.accounts.list');
      await getAccounts('admin.accounts.archived.list');
    });

    it('runs a mutation with input through a mount, procedure middleware last', async () => {
      const response = await request(app.getHttpServer())
        .post('/trpc/admin.accounts.rename')
        .send({ name: '  Ada  ' })
        .expect(200);

      expect(response.body.result.data).toEqual({
        name: 'Ada',
        middlewares: ['admin', 'accounts', 'rename'],
      });
    });

    it('does not serve a mounted provider at the root', async () => {
      await request(app.getHttpServer())
        .get('/trpc/accountsProcedures.list')
        .expect(404);
    });
  });
});
