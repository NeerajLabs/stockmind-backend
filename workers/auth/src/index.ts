import { Hono } from "hono";
import { cors } from "hono/cors";
import { createAuth, parseTrustedOrigins, type AuthEnv } from "./auth";

const app = new Hono<{ Bindings: AuthEnv }>();

app.use("*", async (c, next) => {
  const origins = parseTrustedOrigins(c.env.CORS_ALLOWED_ORIGINS);
  const middleware = cors({
    origin: origins,
    allowHeaders: ["Content-Type", "Authorization", "X-Organization-Id"],
    allowMethods: ["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"],
    credentials: true,
    maxAge: 600,
  });
  return middleware(c, next);
});

app.get("/health", (c) =>
  c.json({
    status: "ok",
    service: "stockmind-auth-worker",
    timestamp: new Date().toISOString(),
  })
);

app.on(["GET", "POST", "PUT", "DELETE", "OPTIONS"], "/api/auth/*", async (c) => {
  const { auth, sql } = createAuth(c.env);
  try {
    return await auth.handler(c.req.raw);
  } finally {
    c.executionCtx?.waitUntil(sql.end({ timeout: 2 }));
  }
});

export default app;
