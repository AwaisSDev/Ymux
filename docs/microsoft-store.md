# Publishing YMUX to the Microsoft Store

Store installs are signed by Microsoft, so Windows shows **Eris Labs** as the
publisher and no "Windows protected your PC" warning. CI builds the package
(`ymux.msix`) on every push; these steps are the one-time setup.

## 1. Developer account (free for individuals)

1. Go to <https://storedeveloper.microsoft.com> and sign up with a Microsoft account.
2. Choose the account type. Set the **publisher display name** to `Eris Labs`.
3. Complete identity verification.

Individual accounts are free; company accounts need business verification.
Check that individual registration is open in your country.

## 2. Reserve the name

Partner Center → Apps and games → **New product** → **MSIX or PWA app** →
reserve the name **YMUX**.

## 3. Copy the identity into GitHub

In the product, open **Product management → Product identity**. Copy three
values into the repository's **Settings → Secrets and variables → Actions →
Variables** tab (Variables, not Secrets):

| Variable | Partner Center field | Looks like |
|---|---|---|
| `MSIX_IDENTITY_NAME` | Package/Identity/Name | `ErisLabs.YMUX` |
| `MSIX_PUBLISHER` | Package/Identity/Publisher | `CN=1A2B3C4D-...` |
| `MSIX_PUBLISHER_DISPLAY_NAME` | Package/Properties/PublisherDisplayName | `Eris Labs` |

Push any commit (or re-run the CI workflow) so the next package carries them.

## 4. Download the package

Open the latest CI run under the repository's **Actions** tab. At the bottom,
under Artifacts, download **msix-for-microsoft-store** and unzip it to get
`ymux.msix`. Do not sign it: the Store signs it.

## 5. Submit

In the product, **Start your submission**:

- **Packages:** upload `ymux.msix`.
- **Pricing:** Free.
- **Properties:** category *Developer tools*. The package declares the
  `runFullTrust` capability (it is a desktop app that starts terminals);
  explain: "YMUX is a terminal multiplexer: it starts shells and coding-agent
  CLIs in pseudo-terminals and opens its UI in the user's browser."
- **Store listing:** description, at least one screenshot (the app
  screenshots on ymux.site work), and the privacy policy URL
  (telemetry is described in the README).
- **Age ratings:** fill in the questionnaire.

Certification usually takes one to three days.

## Updates

Bump `version` in `Cargo.toml` and push. CI publishes the GitHub release and a
new `ymux.msix`; upload it in a new Store submission.
