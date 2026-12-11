# Viabilidad técnica y legal de la integración con Spotify API y reproducción de audio

> **Contexto:** Investigación para el ticket [#2](https://github.com/Albertmnz07/SpotifyAdviento/issues/2) (*Spotify API integration and audio playback viability*).
> **Fecha de verificación:** Diciembre de 2026.
> **Premisa del producto:** Aplicación web personal donde un **Creador** (con cuenta personal **Spotify Premium**) crea calendarios de adviento musicales y los comparte mediante enlace con **Visitantes** que **no** tienen por qué tener cuenta de Spotify ni suscripción Premium.

---

## Resumen ejecutivo

1. **Búsqueda y metadatos (nombre, artista, ID, carátula):** **Viable** desde el backend mediante el flujo **OAuth 2.0 Client Credentials** contra la Spotify Web API (`GET /v1/search` y `GET /v1/tracks/{id}`), apoyado en la cuenta **Spotify Premium** del Creador (requisito obligatorio desde febrero de 2026 para operar en *Personal Tier*). Además, **Spotify oEmbed** (`https://open.spotify.com/oembed`) permite obtener título, carátula y embed de una URL de Spotify sin autenticación ni cuota Web API.
2. **Audio directo mediante `preview_url`:** **No viable.** El campo `preview_url` está deprecado/anulable y restringido para apps nuevas y en *Personal Tier* (antes *Development Mode*), devolviendo `null` en la gran mayoría de pistas.
3. **Reproducción en el navegador para Visitantes sin login ni Premium:** **Viable exclusivamente mediante Spotify Embed + iFrame API.** No requiere autenticación ni consume cuota de la Web API; reproduce **previews de 30 segundos** para Visitantes sin sesión (o sin Premium) y **pista completa** automáticamente si el Visitante tiene sesión iniciada con Spotify Premium en su navegador. Permite control programático de una sola pista a la vez (`loadUri`, `play`, `pause`, `togglePlay`, `destroy`) y seguimiento de progreso vía `playback_update`.
4. **Web Playback SDK:** **No viable para Visitantes.** Exige login OAuth del Visitante, cuenta Spotify Premium activa (excluyendo planes *mobile-only*) y que el usuario figure en la allowlist de máximo **5 usuarios** del *Personal Tier*.
5. **Límites de cuota y elegibilidad (2026):** Un proyecto personal opera bajo **Personal Tier** (máximo 5 usuarios autenticados, cuotas por cuenta de desarrollador, `limit` máximo de 10 en búsqueda) y **no es elegible** para **Business Tier** (que exige empresa registrada y verificación KYB). Sin embargo, como **solo el backend** llama a la Web API (con Client Credentials, sin login de Visitantes) y los Visitantes únicamente cargan **Spotify Embeds**, el tope de 5 usuarios **no limita** el número de Visitantes que pueden abrir y escuchar un calendario compartido.
6. **Cumplimiento legal y de marca:** Prohibido descargar/cachear audio o alterar/ocultar el reproductor embebido; la caché de metadatos/carátulas debe ser temporal y refrescable; toda metadata requiere atribución visible de Spotify; y el nombre público de la app **no puede incluir la palabra "Spotify"**.

---

## 1. Autenticación y autorización para búsqueda y metadatos (Backend vs Frontend)

### Opciones oficiales de Spotify Web API

| Flujo OAuth 2.0 | Dónde corre | ¿Usa Client Secret? | ¿Requiere login de usuario? | Viabilidad para el MVP |
| --- | --- | --- | --- | --- |
| **Client Credentials Flow** | Solo backend (server-to-server) | Sí | No | **Recomendado** para búsqueda (`GET /v1/search`) y metadatos públicos (`GET /v1/tracks/{id}`). |
| **Authorization Code with PKCE** | Frontend / SPA | No | Sí | **No recomendado** para el MVP: obligaría al usuario a iniciar sesión y consumiría plazas de la allowlist de 5 usuarios del *Personal Tier*. |
| **Spotify oEmbed API** | Backend o frontend | No | No | **Complemento / fallback útil** para resolver metadatos básicos (`title`, `thumbnail_url`, `html`) a partir de una URL de Spotify sin autenticación ni cuota Web API. |

### Detalles verificados

- **Client Credentials Flow:** Permite obtener un `access_token` de aplicación enviando `POST https://accounts.spotify.com/api/token` con `grant_type=client_credentials` y autenticación HTTP Basic (`Client ID:Client Secret`). El token expira a los **3600 segundos (1 hora)**, no emite `refresh_token` y da acceso únicamente a endpoints de catálogo público (no a datos privados de usuarios).
  - Fuente: [Authorization — Spotify Web API](https://developer.spotify.com/documentation/web-api/concepts/authorization), [Client Credentials Flow](https://developer.spotify.com/documentation/web-api/tutorials/client-credentials-flow).
- **Límite de búsqueda en `GET /v1/search`:** En la referencia actual de la Web API, el parámetro `limit` tiene valor por defecto **`5`** y rango permitido **`0` a `10`** (reducido frente al antiguo límite de 50). La UI de búsqueda del Creador debe paginar con `offset` o mostrar hasta 10 resultados por consulta.
  - Fuente: [Search for Item — Spotify Web API Reference](https://developer.spotify.com/documentation/web-api/reference/search).
- **Authorization Code with PKCE:** Es el flujo obligatorio si una SPA necesitara acceder a datos privados de un usuario sin exponer el `Client Secret`. No es necesario para buscar canciones del catálogo público.
  - Fuente: [Authorization Code with PKCE Flow](https://developer.spotify.com/documentation/web-api/tutorials/code-pkce-flow).
- **Rol de la cuenta Spotify Premium del Creador:**
  - **Lo que SÍ habilita:** Desde la actualización de febrero de 2026, Spotify exige que el propietario de la aplicación tenga una **suscripción activa de Spotify Premium** para registrar y operar una app en *Development Mode* / *Personal Tier*. Por tanto, la cuenta Premium del Creador es **indispensable** para obtener `Client ID` y `Client Secret` y habilitar la búsqueda desde el backend.
  - **Lo que NO habilita:** Los privilegios Premium del Creador **no se transfieren** a los Visitantes ni permiten hacer streaming de pistas completas a terceros sin cuenta Premium.
  - Fuente: [Update on Developer Access and Platform Security (Feb 6, 2026)](https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security), [Quota Modes](https://developer.spotify.com/documentation/web-api/concepts/quota-modes).

---

## 2. Estado actual de `preview_url` (previews de 30s en la Web API)

- **Estado:** **Deprecado y no fiable (`null`).**
- En la referencia oficial del objeto `Track` (`GET /v1/tracks/{id}`), el campo `preview_url` está marcado explícitamente como **Deprecated** y **Nullable**.
- Desde los cambios anunciados el **27 de noviembre de 2024**, Spotify restringió el acceso a URLs de preview de 30 segundos (junto con *Audio Features*, *Audio Analysis*, *Recommendations*, etc.) para aplicaciones nuevas y aplicaciones en *Development Mode* (*Personal Tier*). En la práctica, `preview_url` devuelve `null` para la inmensa mayoría de pistas.
- **Conclusión:** **Descartado** construir un reproductor `<audio>` HTML5 propio apoyado en `preview_url`.
- Fuentes: [Changes to the Web API (Nov 27, 2024)](https://developer.spotify.com/blog/2024-11-27-changes-to-the-web-api), [Get Track — Spotify Web API Reference](https://developer.spotify.com/documentation/web-api/reference/get-track).

---

## 3. Opciones de reproducción directa en el navegador

### A. Spotify Embeds + iFrame API (**Viable y recomendado**)

- **Sin autenticación ni cuota Web API:** Tanto los Embeds estándar como la **iFrame API** (`https://open.spotify.com/embed/iframe-api/v1`) y **oEmbed** (`https://open.spotify.com/oembed`) funcionan como componentes embebibles sin `Client ID`, sin OAuth y sin consumir cuota de la Web API.
  - Fuentes: [Spotify Embeds](https://developer.spotify.com/documentation/embeds), [iFrame API Reference](https://developer.spotify.com/documentation/embeds/references/iframe-api), [oEmbed](https://developer.spotify.com/documentation/embeds/concepts/oembed).
- **Comportamiento para Visitantes sin login / sin Premium:**
  - Si el Visitante **no ha iniciado sesión** en Spotify (o tiene cuenta gratuita sin sesión válida en el navegador), el Embed actúa como reproductor de **preview de 30 segundos**.
  - Si el Visitante **sí tiene sesión iniciada con Spotify Premium** en su navegador, Spotify gestiona la sesión de forma interna dentro del `<iframe>` y reproduce la **pista completa** (siempre que el navegador soporte y permita `allow="encrypted-media"`).
  - La aplicación anfitriona **no puede** forzar reproducción completa ni omitir la autenticación/suscripción.
  - Fuentes: [Spotify Embeds](https://developer.spotify.com/documentation/embeds), [Using the iFrame API](https://developer.spotify.com/documentation/embeds/tutorials/using-the-iframe-api).
- **Control programático (una sola pista a la vez y detección de fin):**
  - El `EmbedController` creado con `IFrameAPI.createController(element, options, callback)` expone los métodos:
    - `loadUri(uri)` (ej. `spotify:track:...`)
    - `play()`, `pause()`, `togglePlay()`, `resume()`, `restart()`, `seek(seconds)`, `destroy()`.
  - **Una sola pista a la vez:** Es 100 % viable usando **un único `EmbedController` persistente** (cargando cada día con `loadUri`) o manteniendo una referencia al controlador activo para invocar `pause()` / `destroy()` antes de reproducir otro día.
  - **Detección de fin de reproducción:** La iFrame API emite los eventos `playback_started` y `playback_update`. El payload de `playback_update` incluye:
    - `position` (ms)
    - `duration` (ms)
    - `isPaused` (boolean)
    - `isBuffering` (boolean)
    - `playingURI` (string)
  - No existe un evento dedicado `playback_ended`; el fin se detecta observando `playback_update` cuando `duration > 0 && position >= duration` (o con margen de tolerancia, p. ej. `duration - position <= 500 && isPaused`). *Nota para prototipo:* conviene validar empíricamente en navegador cómo reporta `duration` y el último tick de `position` al finalizar un clip de preview de 30s en modo no autenticado.
  - Fuentes: [iFrame API Reference](https://developer.spotify.com/documentation/embeds/references/iframe-api), [Using the iFrame API](https://developer.spotify.com/documentation/embeds/tutorials/using-the-iframe-api).

### B. Web Playback SDK (**No viable para Visitantes**)

- Exige obligatoriamente:
  1. Un token OAuth válido perteneciente al usuario que escucha (`getOAuthToken`).
  2. Una suscripción **Spotify Premium** activa (los planes *mobile-only* están excluidos).
  3. En *Personal Tier*, cada usuario autenticado debe estar añadido manualmente en la allowlist (máximo 5 usuarios).
- **Conclusión:** Incompatible con la premisa de que cualquier Visitante con enlace pueda escuchar sin login ni Premium.
- Fuente: [Web Playback SDK](https://developer.spotify.com/documentation/web-playback-sdk).

---

## 4. Restricciones de Development Mode / Personal Tier y elegibilidad de Extended Quota / Business Tier (2026)

Spotify reestructuró profundamente el acceso de desarrolladores durante 2026:

1. **Febrero de 2026 (*Update on Developer Access and Platform Security*):**
   - Exigencia de **Spotify Premium** para el propietario de la app en *Development Mode*.
   - Reducción del tope de usuarios autorizados a **5 usuarios** en allowlist.
   - Fuente: [Update on Developer Access and Platform Security (Feb 6, 2026)](https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security).

2. **Diciembre de 2026 (*Updates to Spotify for Developers* — 3 niveles de acceso):**
   - **Personal Tier** *(antes Development Mode)*:
     - Diseñado para proyectos personales, aprendizaje y uso no comercial.
     - Requiere cuenta **Spotify Premium** del desarrollador.
     - Máximo **5 usuarios autenticados** (propietario + usuarios en allowlist del Dashboard).
     - Cuotas evaluadas a nivel de cuenta de desarrollador (`429 Too Many Requests` con motivo `QUOTA_EXCEEDED` y header `Retry-After`).
     - `GET /v1/search` limitado a `limit` máx. 10 (default 5).
     - Refresh tokens de usuario con vida máxima de 6 meses (no afecta a Client Credentials).
   - **Business Tier** *(antes Extended Quota Mode)*:
     - Elimina el límite de 5 usuarios para integraciones públicas.
     - Aunque Spotify eliminó el antiguo requisito de 250.000 MAU, **sigue exigiendo ser una empresa registrada y superar verificación KYB (*Know Your Business*)**.
     - **Elegibilidad para este proyecto:** **No elegible** por ser un proyecto personal no constituido como empresa.
   - **Partner Tier:** Integraciones estratégicas directas con Spotify.
   - Fuentes: [Updates to Spotify for Developers (Dec 8, 2026)](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers), [Quota Modes](https://developer.spotify.com/documentation/web-api/concepts/quota-modes).

3. **Impacto práctico en nuestra arquitectura:**
   - Mientras **ningún Visitante haga login OAuth contra Spotify** y solo el backend llame a la Web API para búsquedas del Creador (usando Client Credentials), el límite de 5 usuarios del *Personal Tier* **no impide** compartir el calendario con decenas o cientos de Visitantes.
   - La única limitación a vigilar es la **cuota agregada de peticiones Web API** de la cuenta del desarrollador, por lo que conviene proteger el endpoint de búsqueda del backend con rate-limiting y evitar llamadas redundantes al renderizar calendarios (sirviendo metadatos desde caché temporal o resolviendo con oEmbed).

---

## 5. Restricciones legales: Developer Policy, Developer Terms y Design & Branding Guidelines

| Área | Regla oficial de Spotify | Implicación para nuestra app |
| --- | --- | --- |
| **Audio y streaming** | Prohibido descargar, ripear, alojar, proxear, cachear o modificar audio de Spotify. Prohibido sincronizar audio con vídeo/anuncios o hacer broadcasting tipo radio no interactiva. | Todo el audio debe reproducirse exclusivamente dentro del `<iframe>` oficial de Spotify Embed. |
| **Integridad de Embeds** | No se pueden ocultar los controles del Embed, cubrirlo con overlays propios para disfrazarlo como reproductor nativo ni colocarlo detrás de muros de pago. | Mostrar el Embed oficial visible e íntegro (en formato compacto o estándar) dentro de la vista del día abierto. |
| **Almacenamiento y caché de metadatos** | Los Developer Terms prohíben construir bases de datos permanentes de contenido de Spotify, pero **permiten caché temporal de metadatos y carátulas** estrictamente necesaria para el rendimiento y funcionalidad de la app, exigiendo mantener los datos actualizados, eliminar datos obsoletos y respetar headers `Cache-Control` / `ETag`. | Guardar el identificador canónico (`spotifyTrackId` / `spotify:track:...`) en el calendario y tratar `title`, `artist` y `coverUrl` como caché temporal con TTL/revalidación periódica (sin exportar ni explotar el catálogo). |
| **Atribución y carátulas** | Toda visualización de metadatos (título, artista, carátula) o reproducción debe acompañarse de la marca Spotify y enlace de vuelta a Spotify. Las carátulas no deben recortarse, distorsionarse ni taparse con logos o botones propios. | Incluir enlace **"Abrir en Spotify"** + atribución oficial y mostrar las portadas íntegras sin overlays encima. |
| **Nombre público de la app** | El nombre de la aplicación **no debe incluir "Spotify"** ni variaciones confusas (se permite usar *"para Spotify"* como descriptor de compatibilidad). | El nombre del repositorio interno (`SpotifyAdviento`) no afecta a terceros, pero el título público en la UI debe evitar "Spotify" en la marca principal (ej. *"Adviento Musical"* o *"Calendario de Adviento para Spotify"*). |

- Fuentes: [Spotify Developer Terms](https://developer.spotify.com/terms), [Spotify Developer Policy](https://developer.spotify.com/policy), [Design & Branding Guidelines](https://developer.spotify.com/documentation/design).

---

## 6. Manejo seguro de credenciales y tokens

1. **Secretos estrictamente en servidor:** `SPOTIFY_CLIENT_ID` y `SPOTIFY_CLIENT_SECRET` deben residir únicamente en variables de entorno del backend (nunca en el repositorio Git ni en variables expuestas al frontend como `VITE_*` / `NEXT_PUBLIC_*`).
2. **Proxy backend con caché de token:** El backend solicita el token de Client Credentials (`POST https://accounts.spotify.com/api/token`), lo mantiene en memoria/caché del servidor y lo renueva automáticamente antes de los 3600s (p. ej. a los 3300s). **Nunca** se devuelve el `access_token` de Spotify al navegador.
3. **Protección de cuota del Creador:** El endpoint de búsqueda del backend (ej. `GET /api/spotify/search?q=...`) debe:
   - Validar y sanitizar `q` y acotar `limit` (`1..10`).
   - Aplicar **debounce** en frontend + **rate-limiting** y caché corta (p. ej. 5–15 min por consulta) en backend para evitar errores `429 QUOTA_EXCEEDED`.
   - Idealmente restringirse al flujo de edición del Creador (o estar fuertemente limitado por IP/sesión).
4. **Resiliencia ante `429`:** Respetar el header `Retry-After` devuelto por Spotify y mostrar un mensaje claro al Creador si se alcanza un límite temporal.
- Fuentes: [Client Credentials Flow](https://developer.spotify.com/documentation/web-api/tutorials/client-credentials-flow), [Quota Modes](https://developer.spotify.com/documentation/web-api/concepts/quota-modes).

---

## 7. Alternativas y fallbacks viables

1. **Reproducción principal (MVP):** **Spotify Embed + iFrame API** con un único controlador activo para garantizar una pista a la vez (30s preview para Visitantes sin sesión, pista completa para Visitantes con sesión Spotify Premium).
2. **Enlace directo a Spotify (siempre presente):** Botón visible **"Abrir en Spotify"** (`https://open.spotify.com/track/{id}`) junto a cada día abierto. Sirve tanto para cumplir atribución como de vía inmediata para que cualquier Visitante escuche la canción completa en su app de Spotify.
3. **Degradación elegante ante bloqueos del navegador:** Si un Visitante usa bloqueadores de contenido, tiene deshabilitado `encrypted-media`, o una pista concreta no dispone de preview en su país, la tarjeta del día sigue mostrando carátula, título, artista, mensaje del Creador y el enlace directo a Spotify sin romper la experiencia.
4. **Fallback de entrada de canciones sin Web API (opcional):** Permitir al Creador **pegar una URL de canción de Spotify** y resolver título + carátula con **Spotify oEmbed** (`GET https://open.spotify.com/oembed?url=...`). Esto funciona incluso si el *Personal Tier* sufre límites de cuota o cambios futuros en la Web API.

---

## Tabla de recomendaciones concretas para el MVP

| Capacidad | Enfoque recomendado para MVP | Alternativa / Fallback | Descartado (y por qué) |
| --- | --- | --- | --- |
| **Búsqueda de canciones (Creador)** | Backend proxy con **Client Credentials Flow** → `GET /v1/search?type=track&limit=10` (usando app *Personal Tier* bajo la cuenta Premium del Creador). | Pegar enlace de Spotify + resolver vía **oEmbed API** (`https://open.spotify.com/oembed`) sin cuota ni auth. | Llamar a Spotify Web API desde el frontend (expone `Client Secret` o fuerza login OAuth con tope de 5 usuarios). |
| **Metadatos (título, artista, carátula)** | Guardar `spotifyTrackId` como referencia canónica + caché temporal de metadatos con TTL/revalidación en backend. | Revalidar con `GET /v1/tracks/{id}` o **oEmbed**. | Almacenamiento permanente sin revalidación (contrario a Developer Terms). |
| **Reproducción en navegador (Visitantes)** | **Spotify Embed + iFrame API** (controlador único gestionado para reproducir una pista a la vez y observar `playback_update`). | Enlace directo **"Abrir en Spotify"** (`open.spotify.com/track/{id}`) si falla el iframe o no hay preview. | `preview_url` (deprecado / `null` desde Nov 2024) y **Web Playback SDK** (exige OAuth + Premium del Visitante + allowlist máx. 5 usuarios). |
| **Seguridad de credenciales** | `SPOTIFY_CLIENT_ID` / `SPOTIFY_CLIENT_SECRET` solo en servidor; caché de token en backend; rate-limit + validación en `/api/spotify/search`. | — | Exponer credenciales o `access_token` en el cliente. |
| **Cumplimiento legal y de marca** | Embed sin alterar, carátula intacta, atribución Spotify + enlace, nombre público sin la palabra `"Spotify"`. | — | Ocultar/rediseñar el iframe de Spotify o cachear/proxear audio. |
