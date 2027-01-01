// wärme checkout server — Go standard library only.
// Configure STRIPE_SECRET_KEY and PORT in the environment.
// The Stripe secret key must never be exposed to the browser.

package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net/http"
	"net/url"
	"os"
	"path"
	"strings"
	"time"
)

const (
	productAmount = "22500" // $225.00 USD; intentionally fixed server-side.
	stripeAPIBase = "https://api.stripe.com/v1"
	maxBodyBytes  = 1 << 20 // 1 MiB
)

type server struct {
	stripeSecret string
	httpClient   *http.Client
	static       http.Handler
}

type billingDetails struct {
	Name       string `json:"name"`
	Email      string `json:"email"`
	Phone      string `json:"phone"`
	Line1      string `json:"line1"`
	Line2      string `json:"line2"`
	City       string `json:"city"`
	State      string `json:"state"`
	PostalCode string `json:"postal_code"`
	Country    string `json:"country"`
}

type createPaymentRequest struct {
	PaymentMethodID string         `json:"paymentMethodId"`
	Billing         billingDetails `json:"billing"`
}

type paymentIntentResponse struct {
	ID           string `json:"id"`
	ClientSecret string `json:"client_secret"`
	Status       string `json:"status"`
	Error        *struct {
		Message string `json:"message"`
	} `json:"error"`
}

func main() {
	secret := strings.TrimSpace(os.Getenv("STRIPE_SECRET_KEY"))
	if secret == "" {
		log.Fatal("STRIPE_SECRET_KEY is required")
	}

	port := strings.TrimSpace(os.Getenv("PORT"))
	if port == "" {
		port = "4242"
	}

	s := &server{
		stripeSecret: secret,
		httpClient: &http.Client{
			Timeout: 20 * time.Second,
		},
		static: http.FileServer(http.Dir("./public")),
	}

	mux := http.NewServeMux()
	mux.HandleFunc("POST /api/create-payment-intent", s.createPaymentIntent)
	mux.HandleFunc("GET /api/payment-status/{id}", s.paymentStatus)
	mux.Handle("/", s.static)

	httpServer := &http.Server{
		Addr:              ":" + port,
		Handler:           securityHeaders(mux),
		ReadHeaderTimeout: 5 * time.Second,
		ReadTimeout:       15 * time.Second,
		WriteTimeout:      30 * time.Second,
		IdleTimeout:       60 * time.Second,
	}

	log.Printf("wärme store listening on :%s", port)
	log.Fatal(httpServer.ListenAndServe())
}

func (s *server) createPaymentIntent(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, maxBodyBytes)
	defer r.Body.Close()

	var req createPaymentRequest
	decoder := json.NewDecoder(r.Body)
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "Invalid checkout request."})
		return
	}
	if err := decoder.Decode(&struct{}{}); !errors.Is(err, io.EOF) {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "Request must contain one JSON object."})
		return
	}

	if strings.TrimSpace(req.PaymentMethodID) == "" {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "Missing payment method."})
		return
	}
	if err := validateBilling(req.Billing); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}

	form := url.Values{}
	form.Set("amount", productAmount)
	form.Set("currency", "usd")
	form.Set("payment_method", strings.TrimSpace(req.PaymentMethodID))
	form.Set("payment_method_types[]", "card")
	form.Set("receipt_email", strings.TrimSpace(req.Billing.Email))
	form.Set("description", "wärme thermostat")
	form.Set("shipping[name]", strings.TrimSpace(req.Billing.Name))
	form.Set("shipping[address][line1]", strings.TrimSpace(req.Billing.Line1))
	form.Set("shipping[address][city]", strings.TrimSpace(req.Billing.City))
	form.Set("shipping[address][state]", strings.TrimSpace(req.Billing.State))
	form.Set("shipping[address][postal_code]", strings.TrimSpace(req.Billing.PostalCode))
	form.Set("shipping[address][country]", strings.TrimSpace(req.Billing.Country))
	if phone := strings.TrimSpace(req.Billing.Phone); phone != "" {
		form.Set("shipping[phone]", phone)
	}
	if line2 := strings.TrimSpace(req.Billing.Line2); line2 != "" {
		form.Set("shipping[address][line2]", line2)
	}
	form.Set("metadata[product]", "warme-thermostat")
	form.Set("metadata[customer_name]", strings.TrimSpace(req.Billing.Name))

	var stripeResponse paymentIntentResponse
	if err := s.stripeRequest(r.Context(), http.MethodPost, "/payment_intents", form, &stripeResponse); err != nil {
		log.Printf("Stripe PaymentIntent creation failed: %v", err)
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "Unable to prepare payment. Please try again."})
		return
	}
	if stripeResponse.ClientSecret == "" {
		log.Printf("Stripe returned PaymentIntent %q without a client secret", stripeResponse.ID)
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "Unable to prepare payment. Please try again."})
		return
	}

	writeJSON(w, http.StatusOK, map[string]string{
		"clientSecret":    stripeResponse.ClientSecret,
		"paymentIntentId": stripeResponse.ID,
	})
}

func (s *server) paymentStatus(w http.ResponseWriter, r *http.Request) {
	id := strings.TrimSpace(r.PathValue("id"))
	if id == "" || !strings.HasPrefix(id, "pi_") || strings.Contains(id, "/") {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "Invalid payment reference."})
		return
	}

	var stripeResponse paymentIntentResponse
	endpoint := "/payment_intents/" + url.PathEscape(id)
	if err := s.stripeRequest(r.Context(), http.MethodGet, endpoint, nil, &stripeResponse); err != nil {
		log.Printf("Stripe PaymentIntent lookup failed: %v", err)
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "Payment could not be found."})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"status": stripeResponse.Status})
}

func validateBilling(b billingDetails) error {
	required := []struct {
		name  string
		value string
	}{
		{"name", b.Name},
		{"email", b.Email},
		{"street address", b.Line1},
		{"city", b.City},
		{"state", b.State},
		{"ZIP code", b.PostalCode},
		{"country", b.Country},
	}
	for _, field := range required {
		if strings.TrimSpace(field.value) == "" {
			return fmt.Errorf("Please provide %s.", field.name)
		}
	}
	if !strings.Contains(strings.TrimSpace(b.Email), "@") {
		return errors.New("Please provide a valid email address.")
	}
	if strings.ToUpper(strings.TrimSpace(b.Country)) != "US" {
		return errors.New("This checkout is currently configured for US shipping addresses.")
	}
	return nil
}

func (s *server) stripeRequest(ctx context.Context, method, endpoint string, form url.Values, out *paymentIntentResponse) error {
	var body io.Reader
	if form != nil {
		body = bytes.NewBufferString(form.Encode())
	}
	req, err := http.NewRequestWithContext(ctx, method, stripeAPIBase+endpoint, body)
	if err != nil {
		return err
	}
	req.SetBasicAuth(s.stripeSecret, "")
	if form != nil {
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	}
	req.Header.Set("Accept", "application/json")

	resp, err := s.httpClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()

	payload, err := io.ReadAll(io.LimitReader(resp.Body, maxBodyBytes))
	if err != nil {
		return err
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		var stripeErr paymentIntentResponse
		if json.Unmarshal(payload, &stripeErr) == nil && stripeErr.Error != nil {
			return fmt.Errorf("Stripe API %s: %s", resp.Status, stripeErr.Error.Message)
		}
		return fmt.Errorf("Stripe API returned %s", resp.Status)
	}
	if err := json.Unmarshal(payload, out); err != nil {
		return fmt.Errorf("decode Stripe response: %w", err)
	}
	return nil
}

func writeJSON(w http.ResponseWriter, status int, value any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(value)
}

func securityHeaders(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("Referrer-Policy", "strict-origin-when-cross-origin")
		w.Header().Set("X-Frame-Options", "DENY")
		if strings.HasPrefix(path.Clean(r.URL.Path), "/api/") {
			w.Header().Set("Cache-Control", "no-store")
		}
		next.ServeHTTP(w, r)
	})
}
