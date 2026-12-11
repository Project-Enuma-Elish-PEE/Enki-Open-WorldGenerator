# Ramificação procedural (base do levementesalgado)

Ordem de crescimento em BFS (k = 0 é o tronco):

1. Tronco em N_0 segmentos, raio r_0(z) = (D/2)·(1 - 0,85·z/H)^0,75.
2. Nós de brotação só para z >= H_base, espaçados por Δz_no.
3. Gatilho: fork(k,j) ⇔ hash(seed,id,k,j,0) < clamp(1-δ+0,12·k, 0,05, 0,95);
   senão ramo lateral único (exceto verticilo, que divide em n_filhos).
4. Azimute pela filotaxia: espiral 137,507764°, alterna 180°+jitter,
   oposta 90°, verticilo 180/m_w, coroa no ápice.
5. Direção: dir_0 = normalize(cos θ_k · T_pai + sin θ_k · R(φ)); depois
   dir(s) = normalize(dir(s-1) + g_trop·Z + tort·jitter).
6. Comprimento L_ramo(k,ρ) = R_c · η^(k-1) · env(ρ), com ρ = z/H e envelopes
   cone / cúpula / guarda / coluna.
7. Raio dos filhos por da Vinci: r_i = r_pai · p_i^(1/α); lateral p_lat,
   codominante p_i normalizado.
8. Folhagem só em segmentos terminais (k >= k_folha), clusters por
   ρ_folha·L_ramo e desbaste determinístico por luz L.

Parâmetros por arquétipo (K_max, n_filhos, q_lat, η, θ, g_trop, env, m_w,
Δz_no/H, k_folha, τ_min, ρ_folha, s_folha, folhagem) estão na especificação
enviada pela equipe; a implementação entra em src/tree.rs na próxima etapa.
