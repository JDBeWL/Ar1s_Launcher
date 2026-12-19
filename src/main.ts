// 先载入 Vuetify 的样式层声明，避免重置样式覆盖组件的字号和字重。
import vuetify from './plugins/vuetify';
import { createApp } from 'vue';
import { createPinia } from 'pinia';
import App from './App.vue';
import router from './router';
import { i18n } from './i18n';
import { installGlobalErrorHandlers } from './utils/globalErrors';

// 全局字体由 style.css 统一声明，使用随应用分发的本地字体子集。
import './style.css';

document.title = 'Ar1s Launcher';

const app = createApp(App);
const pinia = createPinia();

app.use(vuetify);
app.use(i18n);
app.use(pinia);
app.use(router);
installGlobalErrorHandlers(app);
app.mount('#root');
