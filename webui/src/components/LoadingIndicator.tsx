interface LoadingIndicatorProps {
  label: string;
}

export function LoadingIndicator({ label }: LoadingIndicatorProps) {
  return (
    <div class="loading-card" role="status" aria-live="polite">
      <div class="m3-loader" aria-hidden="true">
        <svg class="m3-loader-svg" viewBox="0 0 48 48">
          <path
            fill="currentColor"
            d="M24 3c2.4 0 4.2 2.4 6.4 3.3 2.2.9 5.2-.1 6.9 1.6s.7 4.7 1.6 6.9C39.8 17 42.2 18.8 42.2 21.2s-2.4 4.2-3.3 6.4c-.9 2.2.1 5.2-1.6 6.9s-4.7.7-6.9 1.6C28.2 37 26.4 39.4 24 39.4s-4.2-2.4-6.4-3.3c-2.2-.9-5.2.1-6.9-1.6s-.7-4.7-1.6-6.9C8.2 25.4 5.8 23.6 5.8 21.2s2.4-4.2 3.3-6.4c.9-2.2-.1-5.2 1.6-6.9s4.7-.7 6.9-1.6C19.8 5.4 21.6 3 24 3z"
            transform="translate(0 2.8)"
          />
        </svg>
      </div>
      <span>{label}</span>
    </div>
  );
}
