# Native app

An Expo app for iOS and Android: Expo Router, Uniwind and HeroUI Native. It
signs in through WorkOS and reads the same `api` table from `@ftll/client` as
Web, against Argo through the stage's Router.

## Development

Expo Go cannot receive the sign-in callback, so the app runs as a development
build: a native shell with Expo's developer tools that loads JavaScript from
Metro on your machine. Build and install it once per simulator or device, and
again whenever native code changes, such as after adding a package with native
code:

```sh
task dev              # the stage the app calls; leave it running
task native:ios       # build, install, and start Metro (Xcode)
task native:android   # the same for Android (Android Studio)
task native           # only Metro, for a development build already installed
```

Every native task runs against `STAGE`, like `task dev`, and passes the
stage's origin to the app as `APP_ORIGIN`: its `tailnet` URL when `task dev`
runs on a tailnet, so a phone on the tailnet reaches your laptop, and
otherwise its `url`. An iOS simulator reaches `localhost`; an Android emulator
and physical devices need the tailnet URL. Arguments after `--` reach Expo, such
as `task native:ios -- --device`.

## Variants

`APP_VARIANT` makes one config into three apps that install side by side:

| Variant       | Name         | Bundle ID                 | Scheme         | Built by              |
| ------------- | ------------ | ------------------------- | -------------- | --------------------- |
| `development` | FTLL Dev     | `com.ftll.native.dev`     | `ftll-dev`     | `task native:*`, EAS  |
| `preview`     | FTLL Preview | `com.ftll.native.preview` | `ftll-preview` | EAS, per pull request |
| `production`  | FTLL         | `com.ftll.native`         | `ftll`         | EAS, for the stores   |

`eas.json` sets the variant and the EAS environment per build profile.

## Sign-in

The app is a public WorkOS client: `src/lib/session.ts` opens AuthKit in the
system browser with PKCE, exchanges the code without any secret, and keeps the
tokens in SecureStore. `@ftll/client` asks it for a token per request, so it
refreshes only when a request needs a fresh one, and a refresh WorkOS refuses
signs the device out. Argo accepts the native application's tokens beside the
web one's, and stores a user it has not seen at their first request.

Each WorkOS environment's native application allows its variants' callbacks:
`<scheme>://auth/callback` as a redirect URI and `<scheme>://auth/signed-out` as
a sign-out URI, `ftll-dev` and `ftll-preview` in Development and `ftll` in
Production.

## Telemetry

The app follows [telemetry](../../docs/TELEMETRY.md) like every service.
`src/lib/telemetry.ts` traces what a person does: launching the app, pressing
an action wrapped in `press("<action>", ...)`, and each navigation start an
interaction, and every API request is a client span in it that carries
`traceparent` and the visit's `baggage` to Argo. Traces and logs go to Argo's
relay on the stage's origin as `native`. `src/lib/visitor.ts` keeps the
install's anonymous id and the visit on the device. `src/lib/sentry.ts`
reports errors, and native crashes, straight to the stage account's
`ftll-native` project, linked to their traces; route error boundaries call
`report`. Release builds upload their source maps when the build has a
`SENTRY_AUTH_TOKEN`; development builds never do.

## Builds

EAS builds the app in the cloud; run its CLI through `task native:eas`, which
supplies the stage's environment, such as `task native:eas -- init` once to
create the project. Each pull request gets a preview build against its own
stage: `.eas/workflows/preview-<platform>.yml` reuses a native build while
the fingerprint of its native code matches and repacks it with the pull
request's JavaScript, and a comment on the pull request links the build to
install. See [pull request previews](../../docs/DEPLOYMENTS.md#pull-request-previews).

## Environment

`.env.schema` declares everything the app reads. All of it is compiled into the
app, so every value is public and nothing sensitive may be declared. Metro
inlines each `ENV.KEY` from `#native/env.generated.ts`. `task native` supplies
`APP_ORIGIN` and reads `WORKOS_NATIVE_CLIENT_ID` from the stage account's
Parameter Store, with the stage's Sentry and trace viewer settings; an EAS
build reads them from its EAS environment, which overrides the AWS source. See [environment](../../docs/ENVIRONMENT.md#native-app).
