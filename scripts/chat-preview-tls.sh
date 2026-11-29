#!/usr/bin/env bash
# Shared settings for the deployed TLS service and its disposable smoke.
preview_tls_name=chat-preview.calternal.cloud
preview_tls_ip=10.69.69.237
preview_tls_files="$HOME/.config/calternal-preview-tls"
preview_https_instance=chat-preview-https
preview_https_root="$HOME/Developer/lanes/$preview_https_instance"
IFS= read -r preview_min_port </proc/sys/net/ipv4/ip_unprivileged_port_start
if (( preview_min_port <= 443 )); then
    preview_tls_port=443
    preview_origin="https://$preview_tls_name"
else
    preview_tls_port=8443
    preview_origin="https://$preview_tls_name:$preview_tls_port"
fi

preview_tls_resolve="$preview_tls_name:$preview_tls_port:$preview_tls_ip"

preview_caddyfile() {
    cat <<CADDY
{
    admin off
    auto_https off
    servers {
        protocols h1
    }
}

https://$preview_tls_name:$preview_tls_port {
    bind $preview_tls_ip
    tls "$preview_tls_files/fullchain.pem" "$preview_tls_files/key.pem"
    reverse_proxy 127.0.0.1:$1
}
CADDY
}
