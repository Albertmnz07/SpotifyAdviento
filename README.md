# Musical Advent Calendar (`spotify-adviento`)

Aplicación web de calendarios de adviento musicales en la que un **Creador** selecciona un rango de entre 1 y 31 días consecutivos, asigna una canción de Spotify a cada día y publica el calendario para compartirlo mediante un enlace único (**Share Link**).

Los **Visitantes** acceden al calendario compartido sin necesidad de iniciar sesión ni tener cuenta de Spotify. Cada día se desbloquea según la zona horaria elegida por el Creador, su descubrimiento es compartido entre todos los Visitantes y la reproducción se realiza directamente en el navegador mediante **Spotify Embed / iFrame API**.

---

## Arquitectura y stack

- **Backend (`apps/backend`)**: Rust (edition 2024) con `axum`, `sqlx` (PostgreSQL), `reqwest` y `tokio`. Sirve tanto la API REST (`/api/*`) como los archivos estáticos compilados del frontend, y ejecuta automáticamente las migraciones de base de datos al arrancar.
- **Frontend (`apps/frontend`)**: TypeScript compilado a ES modules en `apps/frontend/dist` (sin bundler externo), con tipos generados desde el contrato JSON Schema en `apps/contracts/api.schema.json`.
- **Base de datos**: PostgreSQL 17 (`postgres:17-alpine`).
- **Orquestación y tareas**: Docker / Docker Compose (`compose.yaml`, `compose.prod.yaml`, `Dockerfile`) y `mise` (`mise.toml`).

---

## Requisitos de acceso a Spotify (claves y permisos)

La integración con Spotify está diseñada para que **solo el backend** consulte la Spotify Web API y **ningún Visitante** necesite autenticarse en Spotify.

### 1. Requisitos de cuenta y nivel de acceso

- **Cuenta Spotify Premium del propietario de la app**: Desde la actualización de febrero de 2026 de Spotify for Developers, es obligatorio que la cuenta propietaria de la aplicación en el [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) tenga una **suscripción activa de Spotify Premium** para operar en **Personal Tier** (antiguo *Development Mode*).
- **Personal Tier es suficiente**:
  - Aunque *Personal Tier* limita los usuarios autenticados por OAuth a un máximo de 5 (y *Business Tier* exige empresa registrada y verificación KYB), esta aplicación **no autentica Visitantes contra Spotify**.
  - Por tanto, el límite de 5 usuarios **no restringe** cuántas personas pueden abrir y escuchar un calendario compartido.
  - Las cuotas de la Web API se aplican de forma agregada a la cuenta de desarrollador (`429 Too Many Requests`). El backend protege esta cuota con caché de pistas y *rate limiting* en los endpoints del Creador.

### 2. Cómo obtener `SPOTIFY_CLIENT_ID` y `SPOTIFY_CLIENT_SECRET`

1. Inicia sesión en el [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) con tu cuenta **Spotify Premium**.
2. Pulsa **Create app** y completa los campos:
   - **App name**: evita usar la palabra `"Spotify"` como marca principal (por política de marca de Spotify; la interfaz pública usa *"Musical Advent Calendar"*).
   - **App description**: descripción breve del proyecto personal.
   - **Redirect URI**: el flujo *Client Credentials* no utiliza redirecciones OAuth de usuario, pero el formulario del Dashboard suele exigir al menos una URL válida (puedes indicar por ejemplo `http://127.0.0.1:3000/callback`).
   - **Which API/SDKs are you planning to use?**: marca **Web API**.
3. Abre **Settings** dentro de la app creada y copia:
   - **Client ID** → `SPOTIFY_CLIENT_ID`
   - **Client Secret** (pulsa *View client secret*) → `SPOTIFY_CLIENT_SECRET`

### 3. Cómo usa la app las credenciales y qué necesita el Visitante

- **Flujo OAuth**: el backend utiliza **Client Credentials Flow** (`POST https://accounts.spotify.com/api/token` con `grant_type=client_credentials`), cachea el `access_token` en memoria y lo renueva automáticamente antes de su expiración (con 60 s de margen).
- **Endpoints de Spotify Web API consumidos** (solo desde el backend, al buscar o publicar como Creador):
  - `GET /v1/search` (búsqueda de canciones, acotada al límite de *Personal Tier* de 10 resultados).
  - `GET /v1/tracks/{id}` (validación y obtención de metadatos).
- **Reproducción para Visitantes**:
  - Se realiza mediante **Spotify Embed + iFrame API**, sin `Client ID`, sin OAuth y sin consumir cuota de la Web API.
  - Visitantes sin sesión o con cuenta gratuita escuchan **previews de 30 segundos**.
  - Visitantes con sesión iniciada de **Spotify Premium** en su navegador escuchan la **pista completa** automáticamente.
  - Cada día descubierto incluye además un enlace directo **Abrir en Spotify** (`https://open.spotify.com/track/{id}`).
- **Seguridad**: `SPOTIFY_CLIENT_ID` y `SPOTIFY_CLIENT_SECRET` deben mantenerse **exclusivamente** en el servidor (variables de entorno). Nunca deben exponerse al frontend ni subirse a Git.

> Para el análisis detallado de políticas, cuotas y viabilidad de audio, consulta [`docs/research/spotify-audio-viability.md`](docs/research/spotify-audio-viability.md).

---

## Variables de entorno

Las plantillas de referencia están en [`.env.example`](.env.example) (desarrollo) y [`.env.prod.example`](.env.prod.example) (producción).

| Variable | Obligatoria | Valor en dev | Valor en prod | Descripción |
| --- | :---: | --- | --- | --- |
| `SPOTIFY_CLIENT_ID` | Sí | *(tu Client ID)* | *(tu Client ID)* | Client ID de la app en Spotify Developer Dashboard. |
| `SPOTIFY_CLIENT_SECRET` | Sí | *(tu Client Secret)* | *(tu Client Secret)* | Client Secret de la app en Spotify Developer Dashboard. |
| `CREATOR_SECRET` | Sí | `change-me-in-local-env` | *(secreto largo aleatorio)* | Clave para iniciar sesión en `/create` y firmar la cookie `creator_session`. |
| `COOKIE_SECURE` | No (def. `false`) | `false` | `true` | Marca la cookie de sesión como `Secure` (exige HTTPS cuando es `true`). |
| `DATABASE_URL` | Sí (backend) | `postgres://postgres:postgres@localhost:5432/spotify_adviento` | *(generada por `compose.prod.yaml`)* | Cadena de conexión a PostgreSQL. |
| `TEST_DATABASE_URL` | Solo tests DB | `postgres://postgres:postgres@localhost:5432/spotify_adviento_test` | — | Base de datos usada por los tests de integración del backend. |
| `POSTGRES_USER` | Compose | `postgres` | `spotify_adviento` | Usuario del contenedor PostgreSQL. |
| `POSTGRES_PASSWORD` | Compose | `postgres` | *(contraseña fuerte)* | Contraseña del contenedor PostgreSQL. |
| `POSTGRES_DB` | Compose | `spotify_adviento` | `spotify_adviento` | Nombre de la base de datos principal. |
| `POSTGRES_PORT` | No (dev) | `5432` | — | Puerto local publicado por `compose.yaml` en `127.0.0.1`. |
| `BIND_ADDR` | No | `127.0.0.1:3000` | `0.0.0.0:3000` | Dirección y puerto donde escucha el servidor Axum. |
| `STATIC_DIR` | No | `apps/frontend/dist` | `/app/static` | Ruta a los archivos estáticos compilados del frontend. |
| `RUST_LOG` | No | `debug` | `info` | Nivel de trazas (`tracing_subscriber`). |
| `APP_PORT` | No (prod) | `3000` | `3000` | Puerto en `127.0.0.1` que expone `compose.prod.yaml` hacia el reverse proxy. |

---

## Despliegue en Desarrollo (Dev)

### Prerrequisitos

- **Docker** y **Docker Compose** (con el daemon en ejecución).
- **[mise](https://mise.jdx.dev/)** *(recomendado)*: instala automáticamente las versiones configuradas en [`mise.toml`](mise.toml) (`rust = "stable"`, `node = "lts"`, `oxlint` y `oxfmt`).
  - *Alternativa sin `mise`*: tener instalados **Rust** (compatible con edition 2024) y **Node.js LTS**.

### Puesta en marcha paso a paso

1. **Instalar herramientas y dependencias del frontend**:
   ```bash
   mise install
   cd apps/frontend
   npm ci
   cd ../..
   ```

2. **Configurar variables de entorno locales**:
   Copia `.env.example` a `.env`:
   ```bash
   cp .env.example .env
   ```
   Edita `.env` y rellena al menos:
   - `SPOTIFY_CLIENT_ID`
   - `SPOTIFY_CLIENT_SECRET`
   - `CREATOR_SECRET` (cualquier valor no vacío para entorno local)

3. **Arrancar todo el entorno de desarrollo**:
   ```bash
   mise run dev
   ```
   Este comando:
   - Levanta PostgreSQL con `compose.yaml` y espera a que esté sano (`db:up`). En el primer arranque, `docker/postgres/init.sql` crea automáticamente también la base de datos `spotify_adviento_test`.
   - Compila y observa cambios del frontend en `apps/frontend/dist` (`frontend:dev`).
   - Arranca el backend Rust (`backend:dev`), que aplica las migraciones SQL automáticamente y sirve la app en `http://127.0.0.1:3000`.

   *(Alternativa manual sin `mise`, en dos terminales)*:
   ```bash
   # Terminal 1: base de datos + frontend en watch
   docker compose up -d --wait
   cd apps/frontend && npm run dev

   # Terminal 2: backend
   cd apps/backend && cargo run
   ```

4. **Verificar que funciona**:
   - Healthcheck: `http://127.0.0.1:3000/api/health` → `{"status":"ok"}`
   - Panel de Creador: `http://127.0.0.1:3000/create` (inicia sesión con el valor de `CREATOR_SECRET`)
   - Vista de Visitante: `http://127.0.0.1:3000/c/{share_token}` (tras publicar un calendario)

### Tareas útiles en desarrollo

| Comando | Qué hace |
| --- | --- |
| `mise run test` | Ejecuta los tests del backend (`cargo test`) y del frontend (`npm test`). |
| `mise run check` | Verifica formato, clippy, `cargo check`, `oxfmt`, `oxlint`, contratos TS, build frontend y sintaxis de Docker Compose. |
| `mise run fmt` | Formatea el código Rust y JS/TS/JSON. |
| `mise run contracts:generate` | Regenera `apps/frontend/src/contracts/api.ts` desde `apps/contracts/api.schema.json`. |
| `mise run db:down` | Detiene el contenedor PostgreSQL de desarrollo. |
| `mise run db:reset` | Borra el volumen local `pg_data_dev` y recrea PostgreSQL desde cero. |

---

## Despliegue en Producción (Prod)

El despliegue en producción utiliza una imagen Docker multi-stage ([`Dockerfile`](Dockerfile)) que compila el frontend, construye el binario Rust en modo `--release --locked` y genera una imagen final mínima basada en `debian:bookworm-slim` ejecutándose como usuario no-root (`app`, UID `10001`).

[`compose.prod.yaml`](compose.prod.yaml) orquesta dos servicios:
- **`postgres`**: PostgreSQL 17 con volumen persistente `pg_data_prod`, accesible **únicamente** dentro de la red interna aislada (`internal: true`), sin puertos expuestos al host.
- **`app`**: binario Rust + estáticos en `/app/static`, conectado a `postgres`, con healthcheck en `/api/health` y puerto publicado únicamente en `127.0.0.1:${APP_PORT:-3000}:3000`.

### Puesta en marcha paso a paso

1. **Preparar las variables de entorno de producción**:
   Crea un archivo `.env` en el servidor a partir de `.env.prod.example`:
   ```bash
   cp .env.prod.example .env
   ```
   Edita `.env` y sustituye todos los valores de ejemplo:
   - `POSTGRES_USER`, `POSTGRES_PASSWORD` (contraseña fuerte) y `POSTGRES_DB`.
   - `CREATOR_SECRET`: genera un secreto criptográficamente seguro (por ejemplo `openssl rand -base64 32`).
   - `COOKIE_SECURE=true` (obligatorio en producción detrás de HTTPS).
   - `SPOTIFY_CLIENT_ID` y `SPOTIFY_CLIENT_SECRET`: tus credenciales del Spotify Developer Dashboard.
   - `APP_PORT`: puerto local en el host al que apuntará el reverse proxy (por defecto `3000`).

2. **Construir la imagen y levantar el stack**:
   Con `mise`:
   ```bash
   mise run prod:build
   mise run prod:up
   ```
   O directamente con Docker Compose:
   ```bash
   docker compose -f compose.prod.yaml build
   docker compose -f compose.prod.yaml up -d --wait
   ```
   > Si prefieres guardar las variables en otro archivo (por ejemplo `.env.prod`), pasa `--env-file .env.prod` a los comandos de `docker compose`.

   Al arrancar el contenedor `app`, las migraciones de `apps/backend/migrations/` se aplican automáticamente sobre PostgreSQL antes de aceptar tráfico.

3. **Comprobar el estado del despliegue**:
   ```bash
   docker compose -f compose.prod.yaml ps
   curl -fsS http://127.0.0.1:3000/api/health
   ```
   Debe responder `{"status":"ok"}`.

4. **Configurar Reverse Proxy con HTTPS (obligatorio para acceso público)**:
   - `compose.prod.yaml` enlaza el puerto únicamente a `127.0.0.1:3000` por seguridad.
   - Coloca un reverse proxy con TLS/HTTPS (Caddy, Nginx, Traefik, etc.) que reenvíe el tráfico público a `http://127.0.0.1:3000`.
   - Ejemplo mínimo con **Caddy**:
     ```caddyfile
     tu-dominio.com {
         reverse_proxy 127.0.0.1:3000
     }
     ```
   - Ejemplo mínimo con **Nginx**:
     ```nginx
     server {
         listen 443 ssl http2;
         server_name tu-dominio.com;

         # Certificados TLS (ej. Let's Encrypt)
         ssl_certificate     /etc/letsencrypt/live/tu-dominio.com/fullchain.pem;
         ssl_certificate_key /etc/letsencrypt/live/tu-dominio.com/privkey.pem;

         location / {
             proxy_pass http://127.0.0.1:3000;
             proxy_set_header Host $host;
             proxy_set_header X-Real-IP $remote_addr;
             proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
             proxy_set_header X-Forwarded-Proto $scheme;
         }
     }
     ```
   - **Nota sobre `COOKIE_SECURE`**: con `COOKIE_SECURE=true`, los navegadores solo enviarán la cookie de sesión del Creador (`/api/creator`) sobre HTTPS. Si pruebas `compose.prod.yaml` en local sin HTTPS, cambia temporalmente a `COOKIE_SECURE=false` y vuelve a `true` antes de exponerlo en producción.

### Operación y mantenimiento en producción

- **Ver logs**:
  ```bash
  docker compose -f compose.prod.yaml logs -f app
  ```
- **Actualizar a una nueva versión**:
  ```bash
  git pull
  docker compose -f compose.prod.yaml build
  docker compose -f compose.prod.yaml up -d --wait
  ```
- **Detener el stack** (conserva los datos del volumen `pg_data_prod`):
  ```bash
  mise run prod:down
  # o: docker compose -f compose.prod.yaml down
  ```
- **Copia de seguridad de PostgreSQL**:
  ```bash
  docker compose -f compose.prod.yaml exec -T postgres pg_dump -U "$POSTGRES_USER" "$POSTGRES_DB" > backup.sql
  ```

---

## Rutas principales de la aplicación

| Ruta | Método | Acceso | Descripción |
| --- | --- | --- | --- |
| `/create` | `GET` | Creador | Interfaz web para autenticar y publicar calendarios. |
| `/c/{share_token}` | `GET` | Público | Interfaz web del Visitante para abrir y escuchar un calendario. |
| `/api/health` | `GET` | Público | Healthcheck de la aplicación y conexión a PostgreSQL. |
| `/api/creator/session` | `GET` / `POST` / `DELETE` | Creador | Consulta, inicio y cierre de sesión mediante cookie firmada. |
| `/api/creator/tracks/search` | `GET` | Creador | Proxy de búsqueda contra Spotify Web API (con rate-limit y caché). |
| `/api/creator/tracks/{spotify_track_id}` | `GET` | Creador | Resolución de metadatos de una pista de Spotify. |
| `/api/creator/calendars` | `POST` | Creador | Publicación de un nuevo calendario inmutable. |
| `/api/calendars/{token}` | `GET` | Público | Consulta del estado actual de un calendario publicado. |
| `/api/calendars/{token}/days/{date}/discover` | `POST` | Público | Descubre un día disponible de forma compartida. |
