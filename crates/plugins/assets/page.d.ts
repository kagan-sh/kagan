interface KaganPageEvent extends CustomEvent<unknown> {
  type: "kagan";
}
declare global {
  interface Window {
    kagan: {
      post(message: unknown): void;
      request(message: unknown): Promise<unknown>;
    };
  }
}
export {};
