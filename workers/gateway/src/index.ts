export interface GatewayEnv {
  AUTH_ORIGIN: string;
  REALTIME_ORIGIN: string;
  API_ORIGIN: string;
}

export function resolveUpstreamOrigin(pathname: string, env: GatewayEnv): string {
  if (pathname.startsWith("/api/auth/")) {
    return env.AUTH_ORIGIN;
  }
  if (pathname.startsWith("/ws/")) {
    return env.REALTIME_ORIGIN;
  }
  return env.API_ORIGIN;
}

export default {
  async fetch(request: Request, env: GatewayEnv): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/gateway/health") {
      return Response.json({ status: "ok", service: "stockmind-gateway-worker" });
    }

    const targetOrigin = resolveUpstreamOrigin(url.pathname, env);
    const targetUrl = new URL(url.pathname + url.search, targetOrigin);

    const headers = new Headers(request.headers);
    headers.set("X-Forwarded-Host", url.host);

    const proxied = new Request(targetUrl.toString(), {
      method: request.method,
      headers,
      body: request.method === "GET" || request.method === "HEAD" ? undefined : request.body,
      redirect: "manual",
    });

    const res = await fetch(proxied);
    if (res.status === 101) {
      return res;
    }

    const outHeaders = new Headers(res.headers);
    outHeaders.set("X-Content-Type-Options", "nosniff");
    outHeaders.set("X-Frame-Options", "DENY");
    outHeaders.set("Referrer-Policy", "strict-origin-when-cross-origin");

    return new Response(res.body, {
      status: res.status,
      statusText: res.statusText,
      headers: outHeaders,
    });
  },
};
