// Nea shows the notifications a page sends as Windows toasts. A service
// worker's notification is not handed to Nea: the engine showed it in its
// own popup. So a page here has no push, and a notification it asks its
// service worker for is sent as a page notification.
(() => {
  if (typeof ServiceWorkerRegistration === 'undefined' || typeof Notification === 'undefined') return;
  const proto = ServiceWorkerRegistration.prototype;
  const push = Object.getOwnPropertyDescriptor(proto, 'pushManager');
  // A subscription made before ends, or the site keeps sending pushes.
  if (push && push.get && Notification.permission === 'granted' && navigator.serviceWorker) {
    navigator.serviceWorker.getRegistrations().then((list) => {
      for (const registration of list) {
        push.get.call(registration).getSubscription()
          .then((subscription) => subscription && subscription.unsubscribe())
          .catch(() => {});
      }
    }).catch(() => {});
  }
  delete proto.pushManager;
  delete window.PushManager;
  proto.showNotification = function (title, options) {
    try {
      // Actions are for service-worker notifications only.
      const { actions, ...rest } = options || {};
      new Notification(title, rest);
    } catch (_) {}
    return Promise.resolve();
  };
})();
