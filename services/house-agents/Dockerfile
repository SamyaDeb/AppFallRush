# House agents + house caster (W5 / W7). Not deployed without Akash's OK.
# Secrets are NOT baked in: pass an env file at run time (docker run --env-file <file outside git, chmod 600>).
FROM node:24-slim
WORKDIR /app
RUN corepack enable
COPY package.json pnpm-lock.yaml .npmrc ./
RUN pnpm install --frozen-lockfile --ignore-workspace
COPY tsconfig.json personas.yaml ./
COPY src ./src
USER node
ENV HOUSE_LOG=json HOUSE_METRICS_BIND=0.0.0.0:8791 HOUSE_STATE_DIR=/tmp/house-runs
EXPOSE 8791
CMD ["node_modules/.bin/tsx", "src/main.ts", "serve"]
