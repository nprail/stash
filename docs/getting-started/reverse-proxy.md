---
title: "HTTPS and reverse proxies"
description: "Serve Stash over HTTPS using Caddy, nginx, Traefik or your NAS's built-in proxy."
---

# HTTPS and reverse proxies

Stash speaks plain HTTP and has no built-in TLS. To use it over the internet, or on any untrusted network, put a reverse proxy in front of it that handles HTTPS. Then tell Stash its public address.

## Settings to change

Whatever proxy you use, set these on Stash:

| Setting | Value | Why |
|---|---|---|
| `STASH_BASE_URL` | `https://files.example.com` | Share links are built from it, so it must be the address people actually use. |
| `STASH_SECURE_COOKIES` | `true` | Marks the session cookie `Secure` so browsers only send it over HTTPS. |
| `STASH_TRUSTED_PROXIES` | your proxy's address, or `private` | Lets Stash see real client addresses. [Details below.](#tell-stash-which-proxy-to-trust) |

In `docker-compose.yml` these are the `environment:` entries; in a config file they are `server.base_url` and `server.secure_cookies`. Restart Stash after changing them.

## Examples

::: tabs
== tab "Caddy" icon:lock
Caddy obtains and renews certificates for you:

```text
files.example.com {
    reverse_proxy localhost:8080
}
```

== tab "nginx" icon:server
```nginx
server {
    listen 443 ssl http2;
    server_name files.example.com;

    # certificates from certbot or similar
    ssl_certificate     /etc/letsencrypt/live/files.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/files.example.com/privkey.pem;

    client_max_body_size 0;          # uploads are chunked, but don't cap anything else
    proxy_request_buffering off;     # stream uploads straight through
    proxy_buffering off;             # stream downloads and "Ask" answers as they arrive

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host              $host;
        proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
        proxy_set_header X-Real-IP         $remote_addr;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

== tab "Traefik" icon:route
With Docker labels on the Stash service:

```yaml
services:
  stash:
    labels:
      - traefik.enable=true
      - traefik.http.routers.stash.rule=Host(`files.example.com`)
      - traefik.http.routers.stash.entrypoints=websecure
      - traefik.http.routers.stash.tls.certresolver=letsencrypt
      - traefik.http.services.stash.loadbalancer.server.port=8080
```

== tab "Synology DSM" icon:hard-drive
Use DSM's built-in reverse proxy. The steps are in the [Synology guide](synology.md#https-and-access-from-outside-your-home).
:::

## Tell Stash which proxy to trust

Behind a reverse proxy, every connection reaches Stash from the proxy, not from the visitor. Stash can use the real client address (for the **audit log** and for **sign-in rate limiting**) by reading the `X-Forwarded-For` header, but only from a proxy you have told it to trust. A header from anyone else is ignored, so a visitor can't forge their address.

Set `STASH_TRUSTED_PROXIES` to the address of your proxy as Stash sees it:

| You run | Set |
|---|---|
| A proxy on the same machine, outside Docker | `127.0.0.1` |
| A proxy in the same Docker network or on the Docker host | `172.16.0.0/12` (Docker's default ranges), or the proxy's exact address |
| A proxy on another machine, such as your router or a Synology | That machine's LAN address, e.g. `192.168.1.10` |
| You aren't sure, and it's all on your home network | `private` (loopback, `10.x`, `172.16-31.x`, `192.168.x`, link-local and unique-local ranges) |

You can list several, separated by commas, and ranges use CIDR notation: `STASH_TRUSTED_PROXIES=127.0.0.1,192.168.1.0/24`.

```yaml
environment:
  STASH_TRUSTED_PROXIES: private
```

How it works: when a connection comes from a trusted proxy, Stash reads `X-Forwarded-For` **from the right**, skipping any further trusted proxies in the chain, and takes the first address that isn't one of yours. Anything a client sneaks in on the left is ignored. If the header is missing it falls back to `X-Real-IP`, and if it is malformed Stash uses the proxy's own address rather than guessing.

::: callout note "Choose the narrowest setting that works"
`private` is convenient, but it means any device on your home network can claim to be someone else in the audit log and dodge the per-address sign-in limit. If you can name the proxy's address, name it. If Stash is reachable from the internet, never trust a range that includes the internet.
:::

To check it worked, sign in and open **Admin → Audit log**. The address next to your sign-in should be yours, not the proxy's.

The common proxies below already add `X-Forwarded-For`: Caddy, Traefik and DSM's reverse proxy do it by default, and the nginx example sets it explicitly.

## Why streaming matters

Turn request and response buffering off in the proxy where you can. Stash streams large downloads and zip archives, and "Ask" answers arrive token by token; a buffering proxy delays both.

## Before you expose it

- Use a strong admin password and consider [two-factor authentication](../guides/users.md#two-factor-authentication) or [passkeys](../guides/users.md#passkeys). Passkeys need the `https://` address and `base_url` set to it.
- Give other people their own accounts with only the folders they need.
- Set `STASH_TRUSTED_PROXIES` so sign-in limits and the audit log see real addresses.
- Keep Stash updated. See [Upgrading](../guides/upgrading.md).
- Read the [security overview](../reference/security.md) so you know what is and isn't protected.
