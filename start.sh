sudo systemctl start docker 

docker compose -f supabase/docker-compose.yml up -d

cargo run -p bot & disown

cd desktop && bun start