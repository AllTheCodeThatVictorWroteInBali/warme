# wärme store — Go + Stripe

A small checkout server using **Go's standard library only**. There are no Go module dependencies and no Node.js runtime.

## Customer flow

`public/product.html` → `public/checkout.html` → `public/success.html`

The checkout page collects the customer's contact and US shipping address, tokenizes card details with Stripe Elements, and submits the Stripe PaymentMethod ID to the Go server. The server creates a PaymentIntent for a fixed **$225.00 USD**. The browser confirms the payment with Stripe.js, including any required 3D Secure step, then displays the thank-you page.

## Requirements

- Go 1.22 or newer
- A Stripe account and API keys
- The Stripe publishable key configured in `public/checkout.html`

## Run locally

From this directory:

```sh
export STRIPE_SECRET_KEY=sk_test_your_secret_key
export PORT=4242
go run .
```

Open <http://localhost:4242>.

For a production build:

```sh
go build -o warme-server .
./warme-server
```

Set `STRIPE_SECRET_KEY` and `PORT` in the hosting environment. The server intentionally does not load `.env` files or use a third-party dotenv package.

## Stripe configuration

1. Replace `STRIPE_PUBLISHABLE_KEY_PLACEHOLDER` in `public/checkout.html` with your Stripe **test** publishable key.
2. Set `STRIPE_SECRET_KEY` in the server environment to the matching Stripe **test** secret key.
3. Test successful payments, declines, and any required 3D Secure authentication with Stripe test cards.
4. Before launch, switch to live keys, serve the site over HTTPS, and configure a verified Stripe webhook for `payment_intent.succeeded` as the fulfillment source of truth.

## Important launch work still required

- The amount is fixed server-side at $225.00. Do not accept a price sent by the browser.
- The current page displays shipping as included, and this example does not calculate sales tax. Configure and disclose the actual tax and shipping policy before taking live orders.
- Add persistent order storage, inventory checks, and Stripe idempotency keys before production.
- Verify webhook signatures and fulfill orders from verified webhook events, not from the browser's success redirect.
- Add operational monitoring, rate limiting, and a privacy/retention policy appropriate for customer data.

## API

- `POST /api/create-payment-intent` — accepts `{ "paymentMethodId": "pm_...", "billing": { ... } }`, validates required US shipping fields, and returns `{ "clientSecret": "...", "paymentIntentId": "pi_..." }`.
- `GET /api/payment-status/{id}` — returns the PaymentIntent status for a Stripe `pi_...` identifier.

The Stripe secret key is used only on the server. Card number/CVC data is collected by Stripe Elements and is not posted to this server.
