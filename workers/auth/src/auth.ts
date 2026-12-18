import { betterAuth } from "better-auth";
import { drizzleAdapter } from "better-auth/adapters/drizzle";
import { createAccessControl } from "better-auth/plugins/access";
import { jwt, organization } from "better-auth/plugins";
import {
  defaultStatements,
  ownerAc,
  adminAc,
  memberAc,
} from "better-auth/plugins/organization/access";
import { drizzle } from "drizzle-orm/postgres-js";
import postgres from "postgres";
import * as schema from "./db/schema";

export interface AuthEnv {
  HYPERDRIVE?: { connectionString: string };
  DATABASE_URL?: string;
  BETTER_AUTH_SECRET: string;
  BETTER_AUTH_URL: string;
  JWT_ISSUER?: string;
  JWT_AUDIENCE?: string;
  CORS_ALLOWED_ORIGINS?: string;
}

const statements = {
  ...defaultStatements,
  warehouse: ["create", "read", "update", "delete"],
  layout: ["read", "write", "publish"],
  inventory: ["read", "write", "transfer", "import_export"],
  task: ["read", "assign", "execute", "review"],
  optimization: ["run", "apply"],
  alert: ["read", "manage"],
  simulation: ["run"],
  ai: ["query", "manage_documents"],
} as const;

export const ac = createAccessControl(statements);

export const ownerRole = ac.newRole({
  ...ownerAc.statements,
  warehouse: ["create", "read", "update", "delete"],
  layout: ["read", "write", "publish"],
  inventory: ["read", "write", "transfer", "import_export"],
  task: ["read", "assign", "execute", "review"],
  optimization: ["run", "apply"],
  alert: ["read", "manage"],
  simulation: ["run"],
  ai: ["query", "manage_documents"],
});

export const adminRole = ac.newRole({
  ...adminAc.statements,
  warehouse: ["create", "read", "update", "delete"],
  layout: ["read", "write", "publish"],
  inventory: ["read", "write", "transfer", "import_export"],
  task: ["read", "assign", "execute", "review"],
  optimization: ["run", "apply"],
  alert: ["read", "manage"],
  simulation: ["run"],
  ai: ["query", "manage_documents"],
});

export const warehouseManagerRole = ac.newRole({
  ...memberAc.statements,
  warehouse: ["create", "read", "update"],
  layout: ["read", "write", "publish"],
  inventory: ["read", "write", "transfer", "import_export"],
  task: ["read", "assign", "execute", "review"],
  optimization: ["run", "apply"],
  alert: ["read", "manage"],
  simulation: ["run"],
  ai: ["query", "manage_documents"],
});

export const supervisorRole = ac.newRole({
  ...memberAc.statements,
  warehouse: ["read"],
  layout: ["read"],
  inventory: ["read", "write", "transfer"],
  task: ["read", "assign", "execute", "review"],
  optimization: ["run"],
  alert: ["read", "manage"],
  simulation: ["run"],
  ai: ["query"],
});

export const workerRole = ac.newRole({
  ...memberAc.statements,
  warehouse: ["read"],
  layout: ["read"],
  inventory: ["read"],
  task: ["read", "execute"],
  alert: ["read"],
  ai: ["query"],
});

export function parseTrustedOrigins(raw?: string): string[] {
  if (!raw) return ["http://localhost:3000", "http://localhost:5173"];
  return raw
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

/**
 * Instantiates Better Auth per-request using Cloudflare Hyperdrive's connection string.
 */
export function createAuth(env: AuthEnv) {
  const connectionString = env.HYPERDRIVE?.connectionString ?? env.DATABASE_URL;
  if (!connectionString) {
    throw new Error("Missing HYPERDRIVE binding or DATABASE_URL");
  }

  const sql = postgres(connectionString, {
    max: 3,
    fetch_types: false,
  });
  const db = drizzle(sql, { schema });

  const trustedOrigins = parseTrustedOrigins(env.CORS_ALLOWED_ORIGINS);
  const issuer = env.JWT_ISSUER ?? env.BETTER_AUTH_URL;
  const audience = env.JWT_AUDIENCE ?? "stockmind-api";

  return {
    sql,
    auth: betterAuth({
      database: drizzleAdapter(db, {
        provider: "pg",
        schema,
      }),
      secret: env.BETTER_AUTH_SECRET,
      baseURL: env.BETTER_AUTH_URL,
      trustedOrigins,
      emailAndPassword: {
        enabled: true,
        minPasswordLength: 8,
        async sendResetPassword({ user: targetUser, url }) {
          // In production, hook an email provider (e.g. Resend/Postmark via env secret).
          // Logging tokenless notification keeps local dev functional without exposing credentials.
          console.log(
            JSON.stringify({
              event: "password_reset_requested",
              user_id: targetUser.id,
              reset_url_present: Boolean(url),
            })
          );
        },
      },
      session: {
        expiresIn: 60 * 60 * 24 * 7,
        updateAge: 60 * 60 * 24,
        cookieCache: {
          enabled: false,
        },
      },
      advanced: {
        useSecureCookies: env.BETTER_AUTH_URL.startsWith("https://"),
        ipAddress: {
          ipAddressHeaders: ["cf-connecting-ip", "x-forwarded-for"],
        },
      },
      plugins: [
        organization({
          ac,
          roles: {
            owner: ownerRole,
            admin: adminRole,
            warehouse_manager: warehouseManagerRole,
            supervisor: supervisorRole,
            worker: workerRole,
          },
          teams: {
            enabled: true,
            maximumTeams: 50,
          },
          allowUserToCreateOrganization: true,
          async sendInvitationEmail(data) {
            console.log(
              JSON.stringify({
                event: "organization_invitation_created",
                organization_id: data.organization.id,
                invitation_id: data.id,
                role: data.role,
              })
            );
          },
        }),
        jwt({
          jwt: {
            issuer,
            audience,
            expirationTime: "15m",
            definePayload: ({ user: u, session: s }) => ({
              sub: u.id,
              email: u.email,
              sid: s.id,
              active_organization_id: s.activeOrganizationId ?? null,
            }),
          },
        }),
      ],
    }),
  };
}
